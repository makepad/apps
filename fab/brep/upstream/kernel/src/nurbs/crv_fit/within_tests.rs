
    use super::*;
    use crate::nurbs::crv_fit::p1::ParamMethod;
    use crate::nurbs::crv_fit::p2::interp;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// The clamped curve of degree `p` on `knots` with control points `points`.
    fn curve(points: &[Vec3], p: usize, knots: Vec<f64>) -> Curve {
        let pw = points.iter().map(|&q| CPoint::from_point(q)).collect();
        Curve::new(pw, p, knots).unwrap()
    }

    /// The cubic through `count + 1` points of `f` at even steps of `t` over `[t0, t1]`.
    fn through(f: impl Fn(f64) -> Vec3, t0: f64, t1: f64, count: u32) -> Curve {
        let points: Vec<Vec3> = (0..=count)
            .map(|i| f(t0 + (t1 - t0) * f64::from(i) / f64::from(count)))
            .collect();
        interp(&points, 3, ParamMethod::ChordLength).unwrap()
    }

    fn involute(t: f64) -> Vec3 {
        let r = 10.0;
        v(
            r * (det::cos(t) + t * det::sin(t)),
            r * (det::sin(t) - t * det::cos(t)),
            0.0,
        )
    }

    fn arc(t: f64) -> Vec3 {
        v(10.0 * det::cos(t), 10.0 * det::sin(t), 0.0)
    }

    fn parabola(t: f64) -> Vec3 {
        v(t, 0.25 * t * t, 0.0)
    }

    fn sources() -> Vec<Curve> {
        vec![
            through(involute, 0.0, 1.5, 30),
            through(arc, 0.0, 2.0, 30),
            through(parabola, -3.0, 3.0, 30),
        ]
    }

    /// The direction of the start's first leg and the end's last leg of `c`.
    fn end_legs(c: &Curve) -> (Vec3, Vec3) {
        let pw = c.cpts();
        let n = pw.len();
        let at = |i: usize| v(pw[i].x, pw[i].y, pw[i].z);
        (at(1) - at(0), at(n - 1) - at(n - 2))
    }

    /// The largest absolute coordinate of `c`'s control points.
    fn size(c: &Curve) -> f64 {
        c.cpts().iter().fold(0.0_f64, |m, q| {
            m.max(q.x.abs()).max(q.y.abs()).max(q.z.abs())
        })
    }

    /// Checks the certified bound against the gap between `source` and `fit` sampled inside
    /// every span of the fit, and that `fit` is clamped on the source's domain with simple
    /// interior knots of degree `p`.
    fn holds(source: &Curve, fit: &WithinFit, p: usize) {
        let knots = fit.curve.knots();
        assert_eq!(fit.curve.degree(), p);
        assert_eq!(knots.len(), fit.curve.cpts().len() + p + 1);
        let (lo, hi) = (source.knots()[0], *source.knots().last().unwrap());
        let tail = knots.len() - p - 1;
        assert!(knots[..=p].iter().all(|&k| k == lo), "{knots:?}");
        assert!(knots[tail..].iter().all(|&k| k == hi), "{knots:?}");
        let inner = &knots[p + 1..tail];
        assert!(inner.windows(2).all(|w| w[0] < w[1]), "{knots:?}");
        let mut breaks = knots.to_vec();
        breaks.dedup();
        for w in breaks.windows(2) {
            for k in 1..8 {
                let t = w[0] + (w[1] - w[0]) * f64::from(k) / 8.0;
                let a = source.eval(t, Side::Left).unwrap();
                let b = fit.curve.eval(t, Side::Left).unwrap();
                let gap = a.distance(b);
                assert!(gap <= fit.bound, "at {t}: {gap} past {}", fit.bound);
            }
        }
        // through the source's two end points
        let (a0, b0) = (
            source.eval(lo, Side::Left).unwrap(),
            fit.curve.eval(lo, Side::Left).unwrap(),
        );
        let (a1, b1) = (
            source.eval(hi, Side::Left).unwrap(),
            fit.curve.eval(hi, Side::Left).unwrap(),
        );
        assert!(a0.distance(b0) <= fit.bound && a1.distance(b1) <= fit.bound);
    }

    /// A source of one cubic span (on [2, 5], not [0, 1]) is in the fit's own space: the first
    /// fit gives it back, within the rounding of the solve and the certificate. The allowance
    /// is a million roundings of the curve's size: the normal equations of the eight samples
    /// on one Bézier span are well conditioned (the cubic Bernstein basis), so the solve's
    /// error is a few hundred roundings at most, and the certificate counts some tens of
    /// `γ_1` of the size.
    #[test]
    fn a_source_of_one_cubic_span_is_given_back_in_one_fit() {
        let bezier = [
            v(0.0, 0.0, 0.0),
            v(1.0, 3.0, 0.0),
            v(4.0, 3.0, 1.0),
            v(5.0, 0.0, 0.0),
        ];
        let knots = vec![2.0, 2.0, 2.0, 2.0, 5.0, 5.0, 5.0, 5.0];
        let source = curve(&bezier, 3, knots.clone());
        let rounding = 1e6 * f64::EPSILON * size(&source);
        let free = refit_within(&source, 3, rounding, None, None, 64).unwrap();
        assert_eq!(free.fits, 1);
        assert!(free.bound <= rounding, "{}", free.bound);
        assert_eq!((free.start_reach, free.end_reach), (None, None));
        assert_eq!(free.curve.knots(), &knots[..]);
        holds(&source, &free, 3);
        // its own end directions: the legs P1 - P0 and P3 - P2, their reaches their lengths
        let (s, e) = (bezier[1] - bezier[0], bezier[3] - bezier[2]);
        let held = refit_within(&source, 3, rounding, Some(s), Some(e), 64).unwrap();
        assert_eq!(held.fits, 1);
        assert!(held.bound <= rounding, "{}", held.bound);
        let (rs, re) = (held.start_reach.unwrap(), held.end_reach.unwrap());
        assert!((rs - s.length()).abs() <= rounding, "{rs}");
        assert!((re - e.length()).abs() <= rounding, "{re}");
        holds(&source, &held, 3);
        // either direction alone
        let start = refit_within(&source, 3, rounding, Some(s), None, 64).unwrap();
        assert_eq!((start.fits, start.end_reach), (1, None));
        assert!(start.bound <= rounding, "{}", start.bound);
        let end = refit_within(&source, 3, rounding, None, Some(e), 64).unwrap();
        assert_eq!((end.fits, end.start_reach), (1, None));
        assert!(end.bound <= rounding, "{}", end.bound);
    }

    /// Sources through points of an involute, a circle arc and a parabola, refitted for a
    /// ladder of tolerances, free and with their own end directions: each fit is within its
    /// tolerance, its bound holds the sampled gap, and a looser tolerance takes no more control
    /// points than a tighter one. The last is a property of the search: which span is halved
    /// does not depend on the tolerance, so the looser tolerance stops on a fit the tighter
    /// one passes through, and its knots are among the tighter one's.
    #[test]
    fn closed_form_sources_are_refitted_within_a_ladder_of_tolerances() {
        for source in sources() {
            let (s, e) = end_legs(&source);
            for (start, end) in [(None, None), (Some(s), Some(e))] {
                let mut counts = Vec::new();
                let mut knots: Vec<Vec<f64>> = Vec::new();
                for tolerance in [1e-2, 1e-4, 1e-6] {
                    let fit = refit_within(&source, 3, tolerance, start, end, 4096).unwrap();
                    assert!(fit.bound <= tolerance, "{} past {tolerance}", fit.bound);
                    assert!(fit.fits >= 1);
                    assert!(fit.start_reach.is_none_or(|r| r > 0.0), "{fit:?}");
                    assert!(fit.end_reach.is_none_or(|r| r > 0.0), "{fit:?}");
                    assert_eq!(fit.start_reach.is_some(), start.is_some());
                    assert_eq!(fit.end_reach.is_some(), end.is_some());
                    // each stored leg is along its direction, and the fit says so
                    assert_eq!(fit.start_turn.is_some(), start.is_some());
                    assert_eq!(fit.end_turn.is_some(), end.is_some());
                    assert!(fit.ends_held(), "{fit:?}");
                    holds(&source, &fit, 3);
                    counts.push(fit.curve.cpts().len());
                    knots.push(fit.curve.knots().to_vec());
                }
                assert!(counts.windows(2).all(|w| w[0] <= w[1]), "{counts:?}");
                // every knot of the looser fit is a knot of the tighter one, to the bit
                for w in knots.windows(2) {
                    assert!(w[0].iter().all(|k| w[1].contains(k)), "{w:?}");
                }
            }
        }
    }

    /// The sine of the angle between `a` and `b`.
    fn sine(a: Vec3, b: Vec3) -> f64 {
        a.cross(b).length() / (a.length() * b.length())
    }

    /// One arc cut in two at 45 degrees, each half interpolated through its own points (the
    /// join point the same bits in both). Refitted with the arc's tangent at the join given to
    /// both, the fits' legs at the join are parallel within rounding: each is its reach along
    /// the one unit direction both fits form from the same direction, plus two roundings per
    /// coordinate (forming `P_n - e T`, subtracting it back) at the size of the join point and
    /// the reach, `4 ε (size + reach) / reach` of sine per leg, and the cross product and
    /// the norms add a few `ε` more (16 allowed). Refitted free, the same measure is larger.
    #[test]
    fn two_halves_of_an_arc_refitted_with_the_shared_tangent_meet_smoothly() {
        let join = std::f64::consts::FRAC_PI_4;
        let first = through(arc, 0.0, join, 8);
        let second = through(arc, join, 2.0 * join, 8);
        let tangent = v(-det::sin(join), det::cos(join), 0.0);
        let tolerance = 1e-4;
        let a = refit_within(&first, 3, tolerance, None, Some(tangent), 4096).unwrap();
        let b = refit_within(&second, 3, tolerance, Some(tangent), None, 4096).unwrap();
        assert!(a.bound <= tolerance && b.bound <= tolerance, "{a:?} {b:?}");
        let (_, la) = end_legs(&a.curve);
        let (lb, _) = end_legs(&b.curve);
        let (ea, sb) = (a.end_reach.unwrap(), b.start_reach.unwrap());
        assert!(ea > 0.0 && sb > 0.0, "{ea} {sb}");
        let at_join = size(&first).max(size(&second));
        let allowed =
            4.0 * f64::EPSILON * ((at_join + ea) / ea + (at_join + sb) / sb) + 16.0 * f64::EPSILON;
        let held = sine(la, lb);
        assert!(held <= allowed, "{held} past {allowed}");
        // each fit says its end is held, so the two meet within twice the angle that means
        assert!(a.ends_held() && b.ends_held(), "{a:?} {b:?}");
        assert!(held <= 2.0 * EFF_ZERO_RAD);

        let a = refit_within(&first, 3, tolerance, None, None, 4096).unwrap();
        let b = refit_within(&second, 3, tolerance, None, None, 4096).unwrap();
        let (_, la) = end_legs(&a.curve);
        let (lb, _) = end_legs(&b.curve);
        let free = sine(la, lb);
        assert!(free > held, "{free} not above {held}");
    }

    /// Too few control points allowed for the tolerance: the search stops at the last fit
    /// that `most` holds, past the tolerance. Four control points of a cubic make one span and
    /// a second span needs five, so `most = 4` makes one fit; the involute is no cubic, so one
    /// span (or a handful) is not within 1e-9 of it.
    #[test]
    fn too_few_control_points_give_the_last_fit_past_the_tolerance() {
        let source = through(involute, 0.0, 1.5, 30);
        let tolerance = 1e-9;
        let one = refit_within(&source, 3, tolerance, None, None, 4).unwrap();
        assert_eq!(one.fits, 1);
        assert_eq!(one.curve.cpts().len(), 4);
        assert!(one.bound > tolerance, "{}", one.bound);
        let few = refit_within(&source, 3, tolerance, None, None, 9).unwrap();
        assert!(few.curve.cpts().len() <= 9);
        assert!(few.bound > tolerance, "{}", few.bound);
        holds(&source, &few, 3);
    }

    /// Degree 2 with both directions starts on two spans: it is refitted, its reaches positive.
    #[test]
    fn a_quadratic_with_both_directions_starts_on_two_spans() {
        let source = through(arc, 0.0, 2.0, 30);
        let (s, e) = end_legs(&source);
        let fit = refit_within(&source, 2, 1e-3, Some(s), Some(e), 4096).unwrap();
        assert!(fit.bound <= 1e-3, "{}", fit.bound);
        assert!(fit.curve.cpts().len() >= 4);
        assert!(fit.start_reach.unwrap() > 0.0 && fit.end_reach.unwrap() > 0.0);
        holds(&source, &fit, 2);
        // the first fit needs four control points
        assert!(matches!(
            refit_within(&source, 2, 1e-3, Some(s), Some(e), 3),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// A direction of any finite length is read as its unit. The source leaves its start along
    /// (1, -2, 0) and reaches its end along (2, 1, 0). The largest direction there is, against
    /// either, is refused before the search like any direction against it: with the raw
    /// vectors the products overflow to infinities of both signs, and their sum compares as
    /// not against. Along the tangents, directions of that size give the fit of their units,
    /// to the bit.
    #[test]
    fn a_direction_of_any_finite_length_is_read_as_its_unit() {
        let source = curve(
            &[
                v(0.0, 0.0, 0.0),
                v(1.0, -2.0, 0.0),
                v(3.0, -3.0, 0.0),
                v(5.0, -2.0, 0.0),
            ],
            3,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        );
        let invalid = |r: Result<WithinFit>| matches!(r, Err(SolidError::InvalidInput { .. }));
        let big = f64::MAX;
        let against_start = Some(v(big, big, 0.0));
        let against_end = Some(v(-big, big, 0.0));
        assert!(invalid(refit_within(
            &source,
            3,
            1e-3,
            against_start,
            None,
            64
        )));
        assert!(invalid(refit_within(
            &source,
            3,
            1e-3,
            None,
            against_end,
            64
        )));
        let (s, e) = (v(1.0, -2.0, 0.0), v(2.0, 1.0, 0.0));
        let small = refit_within(&source, 3, 1e-3, Some(s), Some(e), 64).unwrap();
        let (s, e) = (v(0.5 * big, -big, 0.0), v(big, 0.5 * big, 0.0));
        let large = refit_within(&source, 3, 1e-3, Some(s), Some(e), 64).unwrap();
        assert_eq!(small, large);
        assert!(small.bound <= 1e-3 && small.ends_held(), "{small:?}");
    }

    /// A tolerance below what the certificate's rounding comes to for the source is one no
    /// span's bound can come within. The search stops after its first fit, where it would
    /// halve a span a round up to its limit, and gives that fit back with its bound, which is
    /// not below the floor.
    #[test]
    fn a_tolerance_below_the_floor_of_the_certificate_stops_after_one_fit() {
        for source in sources() {
            let floor = certified_distance_floor(&source).unwrap();
            assert!(floor > 0.0);
            for tolerance in [f64::MIN_POSITIVE, 1e-300, 0.5 * floor] {
                let fit = refit_within(&source, 3, tolerance, None, None, 4096).unwrap();
                assert_eq!(fit.fits, 1, "{tolerance}");
                assert!(fit.bound >= floor, "{} below {floor}", fit.bound);
                assert!(fit.bound > tolerance, "{} within {tolerance}", fit.bound);
                holds(&source, &fit, 3);
            }
        }
    }

    /// A leg a few roundings long is not called along its direction. The source is a cubic of
    /// one span whose control points lie on the grid of the floats near 2^29 (steps of
    /// `g = 2^-23`), forty steps across; its first leg is the step (14, 3). The direction
    /// asked for at the start has the slope `sqrt(2) - 1.2`, which no step of the grid of up
    /// to 64 either way has: the search over every such step below finds the nearest (the
    /// multiples of (14, 3)) 7e-5 radians off. The fit follows the source within the
    /// tolerance with a positive reach; its stored leg is a step of the grid, so it cannot
    /// lie along the direction. The turn says how far off it is, and `ends_held` says no.
    /// The same steps at the origin, a unit each, hold the direction.
    #[test]
    fn a_leg_a_few_roundings_long_is_not_called_along_its_direction() {
        use std::f64::consts::TAU;
        let g = det::powi(2.0_f64, -23);
        let base = det::powi(2.0_f64, 29);
        let steps = [(0.0, 0.0), (14.0, 3.0), (28.0, 12.0), (40.0, 40.0)];
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let d = v(1.0, 2.0_f64.sqrt() - 1.2, 0.0);
        let along = det::atan2(d.y, d.x);
        // the angle between a step of the grid and the direction
        let off = |i: f64, j: f64| {
            let a = (det::atan2(j, i) - along).abs();
            a.min(TAU - a)
        };
        let mut nearest = f64::INFINITY;
        for i in -64_i32..=64 {
            for j in -64_i32..=64 {
                if (i, j) != (0, 0) {
                    nearest = nearest.min(off(f64::from(i), f64::from(j)));
                }
            }
        }
        assert!(nearest > 10.0 * EFF_ZERO_RAD, "{nearest}");

        let far: Vec<Vec3> = steps
            .iter()
            .map(|&(x, y)| v(base + x * g, base + y * g, 0.0))
            .collect();
        let source = curve(&far, 3, knots.clone());
        let tolerance = 8.0 * g;
        let fit = refit_within(&source, 3, tolerance, Some(d), None, 64).unwrap();
        assert!(fit.bound <= tolerance, "{}", fit.bound);
        assert!(fit.start_reach.unwrap() > 0.0, "{:?}", fit.start_reach);
        // the stored leg in steps of the grid: whole numbers, among those searched above
        let (leg, _) = end_legs(&fit.curve);
        let (i, j) = (leg.x / g, leg.y / g);
        assert!(i == i.round() && j == j.round() && leg.z == 0.0, "{leg:?}");
        assert!(i.abs() <= 64.0 && j.abs() <= 64.0, "{i} {j}");
        assert!(i != 0.0 || j != 0.0, "{i} {j}");
        // the turn is the leg's angle from the direction
        let turn = fit.start_turn.unwrap();
        assert!(
            (turn - off(i, j)).abs() < 1e-12,
            "{turn} against {}",
            off(i, j)
        );
        assert!(turn >= nearest, "{turn} against {nearest}");
        assert!(!fit.ends_held());
        assert_eq!(fit.end_turn, None);

        let near: Vec<Vec3> = steps.iter().map(|&(x, y)| v(x, y, 0.0)).collect();
        let source = curve(&near, 3, knots);
        let fit = refit_within(&source, 3, 1e-2, Some(d), None, 64).unwrap();
        assert!(fit.bound <= 1e-2 && fit.ends_held(), "{fit:?}");
        assert!(fit.start_turn.unwrap() < 1e-12, "{:?}", fit.start_turn);
    }

    /// The samples: the first break, then `2 (p + 1)` parameters strictly inside each span and
    /// its right break, strictly increasing; no room inside a span of two neighbouring floats.
    #[test]
    fn the_samples_hold_every_span_and_need_room() {
        let breaks = [2.0, 2.5, 4.0];
        let u = samples(&breaks, 3).unwrap();
        // 1 + 2 spans of (8 inside + 1 break)
        assert_eq!(u.len(), 1 + 2 * 9);
        assert_eq!((u[0], u[9], u[18]), (2.0, 2.5, 4.0));
        assert!(u.windows(2).all(|w| w[0] < w[1]), "{u:?}");
        assert_eq!(
            knots_of(&breaks, 3).unwrap(),
            vec![2.0, 2.0, 2.0, 2.0, 2.5, 4.0, 4.0, 4.0, 4.0]
        );
        // the float after 1
        let next = f64::from_bits(1.0_f64.to_bits() + 1);
        assert_eq!(middle(1.0, next), None);
        assert_eq!(samples(&[1.0, next], 1), None);
        assert_eq!(middle(-f64::MAX, f64::MAX), Some(0.0));
        assert_eq!(samples(&[1.0], 3), None);
    }

    #[test]
    fn hostile_input_is_refused_or_answered_never_a_panic() {
        let source = through(arc, 0.0, 2.0, 30);
        let d = v(0.0, 1.0, 0.0);
        let invalid = |r: Result<WithinFit>| matches!(r, Err(SolidError::InvalidInput { .. }));
        for tolerance in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(invalid(refit_within(&source, 3, tolerance, None, None, 64)));
        }
        assert!(invalid(refit_within(&source, 0, 1e-3, None, None, 64)));
        assert!(invalid(refit_within(
            &source,
            MAX_DEGREE + 1,
            1e-3,
            None,
            None,
            64
        )));
        assert!(invalid(refit_within(
            &source,
            usize::MAX,
            1e-3,
            None,
            None,
            64
        )));
        for most in [0, 1, 3] {
            assert!(invalid(refit_within(&source, 3, 1e-3, None, None, most)));
        }
        assert!(invalid(refit_within(&source, 1, 1e-3, Some(d), None, 64)));
        assert!(invalid(refit_within(&source, 1, 1e-3, None, Some(d), 64)));
        for bad in [
            Vec3::ZERO,
            v(f64::NAN, 0.0, 0.0),
            v(0.0, f64::INFINITY, 0.0),
            v(0.0, 0.0, f64::NEG_INFINITY),
        ] {
            assert!(invalid(refit_within(&source, 3, 1e-3, Some(bad), None, 64)));
            assert!(invalid(refit_within(&source, 3, 1e-3, None, Some(bad), 64)));
        }
        // a direction against the source's own tangent at that end: the end legs of the
        // source's control polygon run along its end tangents, so their opposites run against
        let (s, e) = end_legs(&source);
        assert!(invalid(refit_within(
            &source,
            3,
            1e-3,
            Some(s * -1.0),
            None,
            64
        )));
        assert!(invalid(refit_within(
            &source,
            3,
            1e-3,
            None,
            Some(e * -1.0),
            64
        )));
        // a domain of no length, not finite, or reversed
        let points = [
            v(0.0, 0.0, 0.0),
            v(1.0, 1.0, 0.0),
            v(2.0, 0.0, 0.0),
            v(3.0, 1.0, 0.0),
        ];
        let clamped = |lo: f64, hi: f64| vec![lo, lo, lo, lo, hi, hi, hi, hi];
        for knots in [
            clamped(1.0, 1.0),
            clamped(0.0, f64::NAN),
            clamped(0.0, f64::INFINITY),
            clamped(f64::NEG_INFINITY, 0.0),
            clamped(1.0, 0.0),
        ] {
            let c = curve(&points, 3, knots);
            assert!(invalid(refit_within(&c, 3, 1e-3, None, None, 64)));
        }
        // rational, 2D, unclamped or not finite sources: the evaluation, the fit or the
        // certificate refuses
        let mut rational = source.clone();
        rational.non_rat_to_rat();
        assert!(refit_within(&rational, 3, 1e-3, None, None, 64).is_err());
        let mut flat = source.clone();
        flat.to_2d();
        assert!(refit_within(&flat, 3, 1e-3, None, None, 64).is_err());
        let uniform = vec![-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0];
        let unclamped = curve(&points, 3, uniform);
        assert!(refit_within(&unclamped, 3, 1e-3, None, None, 64).is_err());
        let mut wild = points;
        wild[1].y = f64::NAN;
        let wild = curve(&wild, 3, clamped(0.0, 1.0));
        assert!(refit_within(&wild, 3, 1e-3, None, None, 64).is_err());
        // numbers at the ends of the range are answered: any bound is within the largest
        // tolerance, so one fit; the smallest is out of reach, so the last fit `most` holds
        let loose = refit_within(&source, 3, f64::MAX, None, None, usize::MAX).unwrap();
        assert_eq!(loose.fits, 1);
        let tight = refit_within(&source, 3, f64::MIN_POSITIVE, None, None, 64).unwrap();
        assert!(tight.curve.cpts().len() <= 64);
        assert!(tight.bound > f64::MIN_POSITIVE);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
