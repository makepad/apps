
    use super::*;
    use crate::math::det;
    use crate::nurbs::knots::Side;

    fn pts() -> Vec<Vec3> {
        [
            [0.0, 0.0, 9.0],
            [0.0, 2.5, 8.8],
            [0.0, 5.2, 8.0],
            [0.0, 7.6, 6.4],
            [0.0, 8.8, 4.2],
        ]
        .iter()
        .map(|&[x, y, z]| Vec3::new(x, y, z))
        .collect()
    }

    #[test]
    fn the_curve_leaves_along_the_start_direction_through_every_point() {
        let a = pts();
        let c = interp_end_directions(
            &a,
            3,
            Some(Vec3::new(0.0, 3.0, 0.0)),
            None,
            ParamMethod::ChordLength,
        )
        .unwrap();
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        for (q, t) in a.iter().zip(&u) {
            let p = c.eval(*t, Side::Left).unwrap();
            assert!((p - *q).length() < 1e-9, "{p:?} vs {q:?}");
        }
        let pw = c.cpts();
        let leg = Vec3::new(pw[1].x - pw[0].x, pw[1].y - pw[0].y, pw[1].z - pw[0].z);
        assert!(
            leg.x.abs() < 1e-12 && leg.z.abs() < 1e-12 && leg.y > 0.0,
            "{leg:?}"
        );
    }

    #[test]
    fn an_end_square_to_a_plane_runs_along_its_normal_the_way_the_points_leave_it() {
        // pts() runs from y = 0 out (+y) and falls (-z) at its end, all in x = 0.
        let a = pts();
        let start = square_to_plane(&a, Vec3::new(0.0, -2.0, 0.0), DerivEnd::Start, 1e-5);
        assert_eq!(start.unwrap(), Some(Vec3::new(0.0, 1.0, 0.0)));
        let end = square_to_plane(&a, Vec3::new(0.0, 0.0, 4.0), DerivEnd::End, 1e-5);
        assert_eq!(end.unwrap(), Some(Vec3::new(0.0, 0.0, -1.0)));
        // the points' own plane: no direction leaves it square to it
        for at in [DerivEnd::Start, DerivEnd::End] {
            let own = square_to_plane(&a, Vec3::new(1.0, 0.0, 0.0), at, 1e-5);
            assert_eq!(own.unwrap(), None);
        }
    }

    #[test]
    fn the_sense_skips_points_within_the_tolerance_of_the_ends_plane() {
        // the second point is 1e-6 above z = 0, inside the tolerance; the third is below it
        let a: Vec<Vec3> = [[0.0, 0.0, 0.0], [1.0, 0.0, 1e-6], [2.0, 0.0, -1.0]]
            .iter()
            .map(|&[x, y, z]| Vec3::new(x, y, z))
            .collect();
        let start = square_to_plane(&a, Vec3::new(0.0, 0.0, 1.0), DerivEnd::Start, 1e-5);
        assert_eq!(start.unwrap(), Some(Vec3::new(0.0, 0.0, -1.0)));
        // the end at z = -1: the second point (inward from it) is above, so the curve arrives
        // going down
        let end = square_to_plane(&a, Vec3::new(0.0, 0.0, 1.0), DerivEnd::End, 1e-5);
        assert_eq!(end.unwrap(), Some(Vec3::new(0.0, 0.0, -1.0)));
    }

    #[test]
    fn a_normal_of_any_finite_length_gives_the_same_direction() {
        // its squared length underflows to 0 at 1e-200 and overflows at 1e200
        let a = pts();
        for at in [DerivEnd::Start, DerivEnd::End] {
            let unit = square_to_plane(&a, Vec3::new(0.0, 0.0, 1.0), at, 1e-5).unwrap();
            assert!(unit.is_some(), "{at:?}");
            let subnormal = f64::from_bits(1);
            for z in [1e-200, 1e200, f64::MIN_POSITIVE, subnormal, f64::MAX] {
                let any = square_to_plane(&a, Vec3::new(0.0, 0.0, z), at, 1e-5);
                assert_eq!(any.unwrap(), unit, "{z:e} {at:?}");
            }
        }
    }

    #[test]
    fn square_to_plane_refuses_hostile_input() {
        let a = pts();
        let z = Vec3::new(0.0, 0.0, 1.0);
        for (points, normal, tol) in [
            (&a[..0], z, 1e-5),
            (&a[..], Vec3::ZERO, 1e-5),
            (&a[..], Vec3::new(f64::NAN, 0.0, 1.0), 1e-5),
            (&a[..], Vec3::new(0.0, f64::INFINITY, 1.0), 1e-5),
            (&a[..], z, 0.0),
            (&a[..], z, f64::NAN),
            (
                &[Vec3::ZERO, Vec3::new(f64::INFINITY, 0.0, 0.0)][..],
                z,
                1e-5,
            ),
        ] {
            assert!(
                matches!(
                    square_to_plane(points, normal, DerivEnd::Start, tol),
                    Err(SolidError::InvalidInput { .. })
                ),
                "{points:?} {normal:?} {tol}"
            );
        }
    }

    #[test]
    fn a_direction_of_no_length_is_refused() {
        assert!(matches!(
            interp_end_directions(&pts(), 3, Some(Vec3::ZERO), None, ParamMethod::ChordLength),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    // ---- approx_end_directions ------------------------------------------------------------

    use crate::nurbs::crv_fit::p1::knot_vector_approx;

    /// A least-squares solve given data on its own model: the data carry the evaluation's
    /// rounding (`p + 1` products and sums, a few `EPSILON` times their size), and the normal
    /// equations amplify it by their condition; 2^10 allows a condition of about 2^7 over the
    /// few dozen roundings each entry takes.
    const SOLVE_ROUNDING: f64 = 1024.0 * f64::EPSILON;

    /// The normal equations' residual of a backward-stable solve: each sum carries about
    /// `2p + 1` roundings of the banded LU, the two solves, the 2 by 2 elimination, the
    /// combination of the free points and the evaluation of the residuals, each at most
    /// `EPSILON` times the size of the terms (`sum_k N_i(u_k) (sum_j N_j |P_j| + |a_k|)`); 2^8
    /// covers them with room.
    const NORMAL_ROUNDING: f64 = 256.0 * f64::EPSILON;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn cpt(c: &Curve, i: usize) -> Vec3 {
        let q = c.cpts()[i];
        Vec3::new(q.x, q.y, q.z)
    }

    fn unit(d: Vec3) -> Vec3 {
        d.length_and_unit().unwrap().1
    }

    /// The cubic whose second control point is `p0 + s T_0` and last but one `pn - e T_1`.
    fn model(
        p0: Vec3,
        d0: Vec3,
        s: f64,
        inner: &[Vec3],
        pn: Vec3,
        d1: Vec3,
        e: f64,
        knots: &[f64],
    ) -> Curve {
        let mut c = vec![p0, p0 + unit(d0) * s];
        c.extend_from_slice(inner);
        c.push(pn - unit(d1) * e);
        c.push(pn);
        let pw = c.iter().map(|&q| CPoint::from_point(q)).collect();
        Curve::new(pw, 3, knots.to_vec()).unwrap()
    }

    /// `m + 1` even parameters on `[0, 1]` (the last exactly 1).
    fn even(m: usize) -> Vec<f64> {
        (0..=m).map(|k| k as f64 / m as f64).collect()
    }

    /// Points on the unit circle from angle 0 to 1.2 at the parameters of their angles, and
    /// the arc's tangents at its ends.
    fn arc(m: usize) -> (Vec<Vec3>, Vec<f64>, Vec3, Vec3) {
        let u = even(m);
        let a = u
            .iter()
            .map(|&t| v(det::cos(1.2 * t), det::sin(1.2 * t), 0.0))
            .collect();
        let (s, c) = det::sin_cos(1.2_f64);
        (a, u, v(0.0, 1.0, 0.0), v(-s, c, 0.0))
    }

    /// Points on the parabola `(t, t^2, 0.3 t)`, and its tangents at `t = 0` and `t = 1`.
    fn parabola(m: usize) -> (Vec<Vec3>, Vec<f64>, Vec3, Vec3) {
        let u = even(m);
        let a = u.iter().map(|&t| v(t, t * t, 0.3 * t)).collect();
        (a, u, v(1.0, 0.0, 0.3), v(1.0, 2.0, 0.3))
    }

    fn same_bits(x: &Curve, y: &Curve) -> bool {
        let points = |c: &Curve| -> Vec<[u64; 4]> {
            c.cpts()
                .iter()
                .map(|q| q.to_array().map(f64::to_bits))
                .collect()
        };
        let knots =
            |c: &Curve| -> Vec<u64> { c.knots().iter().copied().map(f64::to_bits).collect() };
        x.degree() == y.degree() && points(x) == points(y) && knots(x) == knots(y)
    }

    fn is_invalid(r: &Result<EndDirectionFit>) -> bool {
        matches!(r, Err(SolidError::InvalidInput { .. }))
    }

    fn is_no_fit(r: &Result<EndDirectionFit>) -> bool {
        matches!(r, Err(e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input)))
    }

    #[test]
    fn with_no_direction_the_fit_is_approx_knots_bit_for_bit() {
        for (a, u, _, _) in [arc(30), parabola(30)] {
            let kv = knot_vector_approx(&u, 6, 3).unwrap();
            let knt = KnotVector::from_slice(&kv).unwrap();
            let fit = approx_end_directions(&a, &u, &knt, 6, 3, None, None).unwrap();
            let plain = approx_knots(&a, &u, &knt, 6, 3).unwrap();
            assert!(same_bits(&fit.curve, &plain));
            assert_eq!((fit.start_reach, fit.end_reach), (None, None));
        }
    }

    /// Fits the model's own points at 21 even parameters with both directions, only the start
    /// and only the end: every control point and reach comes back.
    fn gives_back(model: &Curve, d0: Vec3, s: f64, d1: Vec3, e: f64) {
        let n = model.n();
        let u = even(20);
        let a: Vec<Vec3> = u
            .iter()
            .map(|&t| model.eval(t, Side::Left).unwrap())
            .collect();
        let knt = model.knot_vector().unwrap();
        let size = (0..=n)
            .map(|i| cpt(model, i).length())
            .fold(s.abs().max(e.abs()), f64::max);
        let tol = SOLVE_ROUNDING * size;
        for (start, end) in [(Some(d0), Some(d1)), (Some(d0), None), (None, Some(d1))] {
            let fit = approx_end_directions(&a, &u, &knt, n, 3, start, end).unwrap();
            assert_eq!(fit.curve.knots(), model.knots());
            for i in 0..=n {
                let off = (cpt(&fit.curve, i) - cpt(model, i)).length();
                assert!(off <= tol, "{start:?} {end:?} P{i}: {off:e} > {tol:e}");
            }
            match start {
                Some(_) => assert!((fit.start_reach.unwrap() - s).abs() <= tol),
                None => assert_eq!(fit.start_reach, None),
            }
            match end {
                Some(_) => assert!((fit.end_reach.unwrap() - e).abs() <= tol),
                None => assert_eq!(fit.end_reach, None),
            }
        }
    }

    #[test]
    fn points_of_a_cubic_bezier_on_the_two_lines_give_it_back() {
        let (d0, d1) = (v(1.0, 2.0, 0.5), v(1.0, -1.0, 0.25));
        let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let c = model(
            v(0.5, -1.0, 0.25),
            d0,
            1.5,
            &[],
            v(5.0, 1.0, 2.0),
            d1,
            2.0,
            &knots,
        );
        gives_back(&c, d0, 1.5, d1, 2.0);
    }

    #[test]
    fn points_of_a_cubic_b_spline_on_the_two_lines_give_it_back() {
        let (d0, d1) = (v(1.0, 2.0, 0.5), v(1.0, 1.0, -0.5));
        let knots = [0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0, 1.0];
        let inner = [v(2.0, 2.0, 1.0), v(3.0, 0.0, 2.0), v(4.0, -1.0, 1.0)];
        let c = model(
            Vec3::ZERO,
            d0,
            0.8,
            &inner,
            v(6.0, 0.5, 0.0),
            d1,
            0.9,
            &knots,
        );
        gives_back(&c, d0, 0.8, d1, 0.9);
    }

    #[test]
    fn off_the_model_the_ends_hold_their_directions_and_the_normal_equations_hold() {
        let (n, p) = (6, 3);
        for (a, u, d0, d1) in [arc(30), parabola(30)] {
            let m = a.len() - 1;
            let kv = knot_vector_approx(&u, n, p).unwrap();
            let knt = KnotVector::from_slice(&kv).unwrap();
            for (start, end) in [(Some(d0), Some(d1)), (Some(d0), None), (None, Some(d1))] {
                let fit = approx_end_directions(&a, &u, &knt, n, p, start, end).unwrap();
                let c = &fit.curve;
                let k = c.knots();
                // through the end points exactly: the basis there is (1, 0, ..) and (.., 0, 1)
                assert_eq!(c.eval(u[0], Side::Left).unwrap(), a[0]);
                assert_eq!(c.eval(u[m], Side::Left).unwrap(), a[m]);
                // C'(u_0) = p / (U[p+1] - U[1]) (P_1 - P_0), P_1 - P_0 = s T_0 up to the
                // roundings of P_1, of the sum over the p + 1 basis derivatives and of T_0
                // itself: 16 EPSILON times the derivative's terms covers them (p = 3)
                if let Some(d) = start {
                    let dc = c.derivs(u[0], Side::Left, 1).unwrap()[1];
                    let slope = p as f64 / (k[p + 1] - k[1]);
                    let size: f64 = (0..=p).map(|i| cpt(c, i).length()).sum();
                    let off = dc.cross(unit(d)).length();
                    let tol = 16.0 * f64::EPSILON * slope * size;
                    assert!(off <= tol, "start {off:e} > {tol:e}");
                }
                if let Some(d) = end {
                    let dc = c.derivs(u[m], Side::Left, 1).unwrap()[1];
                    let slope = p as f64 / (k[n + p] - k[n]);
                    let size: f64 = (n - p..=n).map(|i| cpt(c, i).length()).sum();
                    let off = dc.cross(unit(d)).length();
                    let tol = 16.0 * f64::EPSILON * slope * size;
                    assert!(off <= tol, "end {off:e} > {tol:e}");
                }
                // the normal equations: sum_k N_i(u_k) e_k per control point, and its scale
                let mut sums = vec![Vec3::ZERO; n + 1];
                let mut scale = vec![0.0; n + 1];
                for (&uk, &ak) in u.iter().zip(&a).take(m).skip(1) {
                    let b = knt.basis_eval(p, uk, Side::Left).unwrap();
                    let first = b.span - p;
                    let ek = c.eval(uk, Side::Left).unwrap() - ak;
                    let size: f64 = b
                        .values
                        .iter()
                        .enumerate()
                        .map(|(r, nr)| nr * cpt(c, first + r).length())
                        .sum::<f64>()
                        + ak.length();
                    for (r, nr) in b.values.iter().enumerate() {
                        sums[first + r] += ek * *nr;
                        scale[first + r] += nr * size;
                    }
                }
                let lo = if start.is_some() { 2 } else { 1 };
                let hi_end = if end.is_some() { n - 1 } else { n };
                for (i, (sum, sc)) in sums.iter().zip(&scale).enumerate() {
                    let tol = NORMAL_ROUNDING * sc;
                    if (lo..hi_end).contains(&i) {
                        assert!(sum.length() <= tol, "P{i}: {:e} > {tol:e}", sum.length());
                    }
                    if let (1, Some(d)) = (i, start) {
                        let along = unit(d).dot(*sum).abs();
                        assert!(along <= tol, "start reach: {along:e} > {tol:e}");
                    }
                    if let (true, Some(d)) = (i + 1 == n, end) {
                        let along = unit(d).dot(*sum).abs();
                        assert!(along <= tol, "end reach: {along:e} > {tol:e}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_directions_length_does_not_change_the_fit() {
        // length_and_unit divides by the largest coordinate first; scaling a direction by a
        // power of two scales that coordinate and every other exactly, so the unit direction,
        // and with it the whole fit, is the same bit for bit
        for (a, u, d0, d1) in [arc(30), parabola(30)] {
            let kv = knot_vector_approx(&u, 6, 3).unwrap();
            let knt = KnotVector::from_slice(&kv).unwrap();
            for (start, end) in [(Some(d0), Some(d1)), (Some(d0), None), (None, Some(d1))] {
                let base = approx_end_directions(&a, &u, &knt, 6, 3, start, end).unwrap();
                for f in [8.0, 0.125, 1024.0] {
                    let scaled = approx_end_directions(
                        &a,
                        &u,
                        &knt,
                        6,
                        3,
                        start.map(|d| d * f),
                        end.map(|d| d * f),
                    )
                    .unwrap();
                    assert!(same_bits(&scaled.curve, &base.curve), "{f}");
                    assert_eq!(
                        (scaled.start_reach, scaled.end_reach),
                        (base.start_reach, base.end_reach)
                    );
                }
            }
        }
    }

    #[test]
    fn approx_end_directions_refuses_bad_directions_degrees_and_counts() {
        let (a, u, d0, d1) = parabola(30);
        let kv = knot_vector_approx(&u, 6, 3).unwrap();
        let knt = KnotVector::from_slice(&kv).unwrap();
        for bad in [
            Vec3::ZERO,
            v(f64::NAN, 0.0, 1.0),
            v(0.0, f64::INFINITY, 0.0),
        ] {
            for (s, e) in [(Some(bad), None), (None, Some(bad)), (Some(d0), Some(bad))] {
                let r = approx_end_directions(&a, &u, &knt, 6, 3, s, e);
                assert!(is_invalid(&r), "{s:?} {e:?}");
            }
        }
        // degree 1 with a direction
        let kv1 = knot_vector_approx(&u, 6, 1).unwrap();
        let knt1 = KnotVector::from_slice(&kv1).unwrap();
        let r = approx_end_directions(&a, &u, &knt1, 6, 1, Some(d0), None);
        assert!(is_invalid(&r));
        // n = 2 with both directions: the one inner control point cannot lie on both lines;
        // with one direction it is the reach's alone (no free control point)
        let kv2 = knot_vector_approx(&u, 2, 2).unwrap();
        let knt2 = KnotVector::from_slice(&kv2).unwrap();
        let r = approx_end_directions(&a, &u, &knt2, 2, 2, Some(d0), Some(d1));
        assert!(is_no_fit(&r));
        let one = approx_end_directions(&a, &u, &knt2, 2, 2, Some(d0), None).unwrap();
        assert!(one.start_reach.is_some() && one.end_reach.is_none());
        // too few data, knots of the wrong count, n < p
        let r = approx_end_directions(&a[..3], &u[..3], &knt, 6, 3, Some(d0), None);
        assert!(is_no_fit(&r));
        let r = approx_end_directions(&a, &u, &knt, 5, 3, Some(d0), None);
        assert!(is_no_fit(&r));
        let r = approx_end_directions(&a, &u, &knt, 2, 3, Some(d0), None);
        assert!(is_no_fit(&r));
        // no points, fewer parameters than points
        let r = approx_end_directions(&[], &u, &knt, 6, 3, Some(d0), None);
        assert!(is_invalid(&r));
        let r = approx_end_directions(&a, &u[..10], &knt, 6, 3, Some(d0), None);
        assert!(is_invalid(&r));
        // data that do not fix the free control points: every interior parameter the same
        let m = u.len() - 1;
        let same: Vec<f64> = u
            .iter()
            .enumerate()
            .map(|(k, &t)| if k == 0 || k == m { t } else { 0.5 })
            .collect();
        for (s, e) in [(Some(d0), Some(d1)), (Some(d0), None), (None, Some(d1))] {
            let r = approx_end_directions(&a, &same, &knt, 6, 3, s, e);
            assert!(is_no_fit(&r), "{s:?} {e:?}");
        }
    }

    /// Knots not clamped to the degree are refused with a direction. The knots here are
    /// uniform (-2 to 3 in steps of 1) for degree 2, so the domain is `[0, 1]` and no end
    /// knot is repeated: the basis reads as a clamped one at the domain's first knot only, and
    /// a curve of the solve would leave its first data point just past it.
    #[test]
    fn knots_not_clamped_to_the_degree_are_refused_with_a_direction() {
        let knots = [-2.0, -1.0, 0.0, 1.0, 2.0, 3.0];
        let knt = KnotVector::from_slice(&knots).unwrap();
        let a = [v(0.0, 0.0, 0.0), v(2.0, 0.0, 0.0), v(2.0, 0.0, 0.0)];
        let u = [0.0, 0.5, 1.0];
        let x = v(1.0, 0.0, 0.0);
        for (s, e) in [(Some(x), None), (None, Some(x))] {
            let r = approx_end_directions(&a, &u, &knt, 2, 2, s, e);
            assert!(
                matches!(&r, Err(err) if matches!(err.nurbs_failure(), Some(NurbsFailure::Knots))),
                "{s:?} {e:?}: {r:?}"
            );
        }
    }

    /// Data that are not finite, or too large for the arithmetic, give an error: never a
    /// curve with a reach or a control point that is not finite.
    #[test]
    fn data_not_finite_or_too_large_never_give_a_curve_of_such_numbers() {
        let (a, u, d0, d1) = parabola(12);
        let kv = knot_vector_approx(&u, 6, 3).unwrap();
        let knt = KnotVector::from_slice(&kv).unwrap();
        let finite = |f: &EndDirectionFit| {
            f.curve
                .cpts()
                .iter()
                .all(|q| q.x.is_finite() && q.y.is_finite() && q.z.is_finite())
                && [f.start_reach, f.end_reach]
                    .into_iter()
                    .flatten()
                    .all(f64::is_finite)
        };
        for (s, e) in [(Some(d0), Some(d1)), (Some(d0), None), (None, Some(d1))] {
            // a sample that is not a number spoils every sum it enters; so does an end point
            // that is not finite
            for (at, bad) in [(6, f64::NAN), (0, f64::INFINITY), (12, f64::NAN)] {
                let mut data = a.clone();
                data[at] = v(bad, 0.0, 0.0);
                let r = approx_end_directions(&data, &u, &knt, 6, 3, s, e);
                assert!(r.is_err(), "{s:?} {e:?} {at} {bad}: {r:?}");
            }
            // a sample at the top of the floating range: whether the solve overflows or not,
            // what it gives back is finite
            for big in [f64::MAX, -f64::MAX, 1e300] {
                let mut data = a.clone();
                data[6] = v(big, big, 0.0);
                if let Ok(fit) = approx_end_directions(&data, &u, &knt, 6, 3, s, e) {
                    assert!(finite(&fit), "{s:?} {e:?} {big}: {fit:?}");
                }
            }
        }
        // the largest sample with a start direction along x: the reach overflows
        let mut data = a.clone();
        data[6] = v(f64::MAX, 0.0, 0.0);
        if let Ok(fit) = approx_end_directions(&data, &u, &knt, 6, 3, Some(v(1.0, 0.0, 0.0)), None)
        {
            assert!(finite(&fit), "{fit:?}");
        }
    }

    #[test]
    fn approx_end_directions_never_panics_on_hostile_input() {
        let (a, u, d0, d1) = parabola(12);
        let kv = knot_vector_approx(&u, 6, 3).unwrap();
        let reversed: Vec<f64> = kv.iter().rev().copied().collect();
        let equal = vec![0.5; kv.len()];
        let nan_u = vec![f64::NAN; u.len()];
        let wild_u: Vec<f64> = u.iter().map(|t| t * 1e300 - 5.0).collect();
        let bad_a = vec![v(f64::INFINITY, 0.0, f64::NAN); a.len()];
        let counts = [
            (6, 3),
            (3, 2),
            (6, 0),
            (0, 0),
            (usize::MAX, 3),
            (6, usize::MAX),
            (usize::MAX, usize::MAX),
        ];
        let ends = [
            (Some(d0), Some(d1)),
            (Some(d0), None),
            (None, Some(d1)),
            (None, None),
        ];
        for knots in [&kv, &reversed, &equal] {
            let knt = KnotVector::from_slice(knots).unwrap();
            for (pts, par) in [(&a, &u), (&a, &nan_u), (&a, &wild_u), (&bad_a, &u)] {
                for &(n, p) in &counts {
                    for &(s, e) in &ends {
                        let _ = approx_end_directions(pts, par, &knt, n, p, s, e);
                    }
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
