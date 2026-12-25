
    use super::*;

    #[test]
    fn a_backtracking_hermite_reaches_its_inner_projected_maximum() {
        use crate::curve::hermite_curve::HermiteCurve;

        let z = Vec3::new(0.0, 0.0, 1.0);
        // z(t) = 4t - 3t², with its maximum at t = 2/3.
        let curve = Curve::from(HermiteCurve::new(Vec3::ZERO, z * 4.0, z, z * -2.0, 3));
        let [low, high] = curve
            .directional_ends(
                &Kernel::default(),
                &curve.natural_interval(),
                Vec3::new(1.0, 0.0, 1.0),
            )
            .unwrap();
        assert_eq!(low, Vec3::ZERO);
        assert!((high.z - 4.0 / 3.0).abs() <= 4.0 * f64::EPSILON, "{high:?}");
    }

    #[test]
    fn a_spline_reaches_its_inner_projected_maximum() {
        for (x, way) in [
            (0.0, Vec3::new(1.0, 1e-14, 0.0)),
            (9_007_199_254_740_992.0, Vec3::new(0.6, 0.8, 0.0)),
        ] {
            let c = out_of_bounds_quadratic(
                &[[x, 0.0, 0.0], [x, 1.0, 1.0], [x, 0.0, 2.0]],
                None,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            );
            let [low, high] = c
                .directional_ends(&Kernel::default(), &c.natural_interval(), way)
                .unwrap();
            assert!(
                low.y.abs() < 1e-12 && (high.y - 0.5).abs() < 1e-12,
                "{low:?} .. {high:?}"
            );
        }
    }

    /// A piece over [0, 1] with numerator `coefs` (each within `err`), whose coordinate
    /// runs from 0 to 1 (so its hull is never flat).
    fn test_piece(coefs: Vec<f64>, err: f64) -> Piece {
        Piece {
            t0: 0.0,
            t1: 1.0,
            num: Bern {
                e: vec![err; coefs.len()],
                v: coefs,
            },
            w_min: 1.0,
            scale: 1.0,
            x: Bern {
                v: vec![0.0, 1.0],
                e: vec![0.0; 2],
            },
            w: Bern {
                v: vec![1.0; 2],
                e: vec![0.0; 2],
            },
        }
    }

    #[test]
    fn halving_reproduces_the_polynomial() {
        // 1 - 3s + s^2 in degree 2 Bernstein form: 1, -0.5, -1.
        let c = [1.0, -0.5, -1.0];
        let (l, r) = Bern {
            v: c.to_vec(),
            e: vec![0.0; 3],
        }
        .halve();
        let (l, r) = (l.v, r.v);
        let f = |s: f64| 1.0 - 3.0 * s + s * s;
        assert_eq!(l.first().copied(), Some(f(0.0)));
        assert_eq!(l.last().copied(), Some(f(0.5)));
        assert_eq!(r.first().copied(), Some(f(0.5)));
        assert_eq!(r.last().copied(), Some(f(1.0)));
    }

    #[test]
    fn isolation_brackets_every_root_of_a_cubic() {
        // (s - 0.2)(s - 0.5)(s - 0.9) in Bernstein form.
        let pw = |s: f64| (s - 0.2) * (s - 0.5) * (s - 0.9);
        // Power coefficients: s^3 - 1.6 s^2 + 0.73 s - 0.09.
        let (a0, a1, a2, a3) = (-0.09, 0.73, -1.6, 1.0);
        let coefs = vec![
            a0,
            a0 + a1 / 3.0,
            a0 + 2.0 * a1 / 3.0 + a2 / 3.0,
            a0 + a1 + a2 + a3,
        ];
        let piece = test_piece(coefs, 1e-15);
        let mut out = Vec::new();
        let mut nodes = 0;
        isolate(&Kernel::default(), &piece, 0.0, 1.0, &mut nodes, &mut out).unwrap();
        for root in [0.2, 0.5, 0.9] {
            assert!(
                out.iter().any(|&(a, b)| a <= root && root <= b),
                "{root} not bracketed in {out:?}"
            );
        }
        for &(a, b) in &out {
            assert!(pw(a).abs() < 1e-12 || pw(b).abs() < 1e-12 || pw(a) * pw(b) <= 0.0);
        }
    }

    /// The tight box of a quadratic over `[0, 1]` with control points `pts` and weights
    /// `w` (`None`: non-rational).
    fn quadratic_box(pts: [[f64; 3]; 3], w: Option<[f64; 3]>) -> crate::geom::extent3d::Extent3d {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let pw = pts
            .iter()
            .enumerate()
            .map(|(i, p)| match w {
                Some(w) => CPoint::new(p[0] * w[i], p[1] * w[i], p[2] * w[i], w[i]),
                None => CPoint::new(p[0], p[1], p[2], NOW),
            })
            .collect();
        let nl = NlCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        let curve = Curve::from(BSplineCurve::from_nurb(nl, 3, false));
        curve
            .calculate_tight_bounding_box(&Kernel::default(), &curve.natural_interval())
            .unwrap()
    }

    /// (#17685) A curve that crawls along x at speed 1e-7 while z rises and falls: at the
    /// peak `|C'|^2 = 1e-14`, under `SM_EFF_ZERO`, so the perpendicular analyses refuse
    /// it, and the curve never stops. The box reaches the peak, 0.5, to 4 ulp.
    #[test]
    fn tight_box_reaches_a_peak_where_the_curve_nearly_stops() {
        let bx = quadratic_box(
            [[0.0, 0.0, 0.0], [0.5e-7, 0.0, 1.0], [1e-7, 0.0, 0.0]],
            None,
        );
        let top = bx.max().z;
        assert!(
            (0.5 - 4.0 * f64::EPSILON * 0.5..=0.5 + 4.0 * f64::EPSILON).contains(&top),
            "{top}"
        );
    }

    /// The same through the rational derivative's numerator: weights 1, 2, 1 put the
    /// peak at t = 1/2, z = 2/3.
    #[test]
    fn tight_box_reaches_a_rational_curves_peak_where_it_nearly_stops() {
        let bx = quadratic_box(
            [[0.0, 0.0, 0.0], [0.5e-7, 0.0, 1.0], [1e-7, 0.0, 0.0]],
            Some([1.0, 2.0, 1.0]),
        );
        let top = bx.max().z;
        let peak = 2.0 / 3.0;
        assert!(
            (peak - 4.0 * f64::EPSILON..=peak + 4.0 * f64::EPSILON).contains(&top),
            "{top}"
        );
    }

    /// (#17894) A Hermite curve's box over an interval past its natural domain [0, 1]
    /// reaches the extremes of the extrapolated cubic (goldens `curve.curve_p9` gen2299
    /// and gen1409). Each expected value is the coordinate at the root of the quadratic
    /// `C'_e` in closed form, evaluated to 80 digits from the stored power coefficients
    /// and rounded to the nearest f64 (-21.550081498956349662, -10.263109697210416546 and
    /// -1.7094077137164749130).
    #[test]
    fn hermite_box_past_the_natural_domain_reaches_the_extrapolated_extremes() {
        use crate::curve::hermite_curve::HermiteCurve;
        use crate::geom::vector3d::Vec3;
        let close = |got: f64, want: f64| (got - want).abs() <= 4.0 * f64::EPSILON * want.abs();
        let k = Kernel::default();
        // gen2299 over [0.3454.., 1.0990..]: y and z are least at t = 1.01265.. and 1.04940..
        let h = Curve::from(HermiteCurve::new(
            Vec3::new(-24.764475207720782, 33.914804157735276, 40.20453211452791),
            Vec3::new(17.302293683225344, 20.451093437799685, 37.49545861097444),
            Vec3::new(14.080432946000627, -21.521127178924747, -9.855079971447076),
            Vec3::new(30.981215111180788, -4.556387745894654, -16.22411528431006),
            3,
        ));
        let ivl = Extent1d::from_min_max(0.3454394395402768, 1.0990214530465379);
        let bx = h.calculate_tight_bounding_box(&k, &ivl).unwrap();
        assert!(close(bx.min().y, -21.55008149895635), "{}", bx.min().y);
        assert!(close(bx.min().z, -10.263109697210416), "{}", bx.min().z);
        // gen1409 over [-0.0941.., 0.6556..]: z is least at t = -0.0055861..
        let h = Curve::from(HermiteCurve::new(
            Vec3::new(-2.190577544349888, 2.06733903830132, -1.7090144666134555),
            Vec3::new(1.7004875847166918, -1.5359313661696896, 0.14054078307885254),
            Vec3::new(-2.8870201748942197, 0.10026274459280593, 2.8302137285376148),
            Vec3::new(2.9667880221770266, 0.6553888862005781, 0.8251558720527767),
            3,
        ));
        let ivl = Extent1d::from_min_max(-0.0941559708344709, 0.6556683361925206);
        let bx = h.calculate_tight_bounding_box(&k, &ivl).unwrap();
        assert!(close(bx.min().z, -1.709407713716475), "{}", bx.min().z);
    }

    /// A degree 2 B-spline with `knots`, control points `pts` and weights `w` (`None`:
    /// non-rational), evaluating past its knots.
    fn out_of_bounds_quadratic(pts: &[[f64; 3]], w: Option<&[f64]>, knots: Vec<f64>) -> Curve {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let pw = pts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let wi = w.and_then(|w| w.get(i).copied());
                match wi {
                    Some(wi) => CPoint::new(p[0] * wi, p[1] * wi, p[2] * wi, wi),
                    None => CPoint::new(p[0], p[1], p[2], NOW),
                }
            })
            .collect();
        let nl = NlCurve::new(pw, 2, knots).unwrap();
        let mut b = BSplineCurve::from_nurb(nl, 3, false);
        b.set_out_of_bounds_enabled(true);
        Curve::from(b)
    }

    /// (#17987) With out-of-bounds evaluation enabled, a B-spline over an interval past
    /// its knots is its first or last polynomial piece extended, and its box reaches that
    /// extension's extremes, each given in closed form:
    ///
    /// - the clamped quadratic (0,0,0), (1,0,1), (2,0,1.2) on [0, 1] has `z = 2t - 0.8t^2`;
    ///   over [0, 2] z is greatest, 1.25, at t = 1.25, past the last knot (the box held
    ///   only z(1) = 1.2 before);
    /// - the same points reversed peak at t = -0.25, before the first knot, over [-1, 1];
    /// - two spans (knots 0, 0, 0, 1, 2, 2, 2) with `x = t`: on [0, 1] `z = 1 - t - t^2`,
    ///   greatest, 1.25, at t = -0.5; on [1, 2] `z = -1 - 3s + s^2` (`s = t - 1`), least,
    ///   -3.25, at t = 2.5. Over [-1, 3] each extension takes its own span's polynomial.
    #[test]
    fn b_spline_box_past_its_knots_reaches_the_extrapolated_extremes() {
        let k = Kernel::default();
        let close = |got: f64, want: f64| (got - want).abs() <= 8.0 * f64::EPSILON * want.abs();
        let clamped = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let c = out_of_bounds_quadratic(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [2.0, 0.0, 1.2]],
            None,
            clamped.clone(),
        );
        let bx = c
            .calculate_tight_bounding_box(&k, &Extent1d::from_min_max(0.0, 2.0))
            .unwrap();
        assert!(close(bx.max().z, 1.25), "{}", bx.max().z);
        let c = out_of_bounds_quadratic(
            &[[2.0, 0.0, 1.2], [1.0, 0.0, 1.0], [0.0, 0.0, 0.0]],
            None,
            clamped,
        );
        let bx = c
            .calculate_tight_bounding_box(&k, &Extent1d::from_min_max(-1.0, 1.0))
            .unwrap();
        assert!(close(bx.max().z, 1.25), "{}", bx.max().z);
        let c = out_of_bounds_quadratic(
            &[
                [0.0, 0.0, 1.0],
                [0.5, 0.0, 0.5],
                [1.5, 0.0, -2.5],
                [2.0, 0.0, -3.0],
            ],
            None,
            vec![0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0],
        );
        let bx = c
            .calculate_tight_bounding_box(&k, &Extent1d::from_min_max(-1.0, 3.0))
            .unwrap();
        assert!(close(bx.max().z, 1.25), "{}", bx.max().z);
        assert!(close(bx.min().z, -3.25), "{}", bx.min().z);
        // Over its knots only, the box is the one without out-of-bounds evaluation.
        let pts = [[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [2.0, 0.0, 1.2]];
        let c = out_of_bounds_quadratic(&pts, None, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        let bx = c
            .calculate_tight_bounding_box(&k, &Extent1d::from_min_max(0.0, 1.0))
            .unwrap();
        let inside = quadratic_box(pts, None);
        assert!(bx.min() == inside.min() && bx.max() == inside.max());
    }

    /// (#17987) A rational extension with positive weights: the 45 degree arc of the unit
    /// circle from (1, 0) (weights 1, cos 22.5 degrees, 1) continues round the circle past
    /// its last knot, to about 188 degrees at t = 20. Its box over [0, 20] reaches
    /// y = 1 (90 degrees) and x = -1 (180 degrees), both past the knots.
    #[test]
    fn a_circle_arcs_extension_reaches_the_circles_extremes() {
        let h = std::f64::consts::FRAC_PI_8;
        let c = out_of_bounds_quadratic(
            &[
                [1.0, 0.0, 0.0],
                [1.0, det::tan(h), 0.0],
                [
                    std::f64::consts::FRAC_1_SQRT_2,
                    std::f64::consts::FRAC_1_SQRT_2,
                    0.0,
                ],
            ],
            Some(&[1.0, det::cos(h), 1.0]),
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let bx = c
            .calculate_tight_bounding_box(&Kernel::default(), &Extent1d::from_min_max(0.0, 20.0))
            .unwrap();
        assert!(
            (bx.max().y - 1.0).abs() <= 16.0 * f64::EPSILON,
            "{}",
            bx.max().y
        );
        assert!(
            (bx.min().x + 1.0).abs() <= 16.0 * f64::EPSILON,
            "{}",
            bx.min().x
        );
    }

    /// (#17987) Bezier weights that are not all positive where the weight is: weights 1,
    /// 0.5, 0.3 give `w = 1 - t + 0.3t^2 > 0`, but over [1, 4] the extension's Bezier
    /// weights are 0.3, -0.3, 1.8. The part is halved until each half's are positive, and
    /// the box over [0, 4] reaches z's least value past the knots: with points (0, 0, 0),
    /// (1, 0, 1), (2, 0, 0), `z = (t - t^2) / w`, least where `1 - 2t + 0.7t^2 = 0`, at
    /// t = (2 + sqrt 1.2) / 1.4 = 2.2110..., z = -10.477225575051661... (to 50 digits,
    /// rounded to the nearest f64).
    #[test]
    fn a_rational_extension_with_a_negative_bezier_weight_is_halved() {
        let c = out_of_bounds_quadratic(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [2.0, 0.0, 0.0]],
            Some(&[1.0, 0.5, 0.3]),
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let bx = c
            .calculate_tight_bounding_box(&Kernel::default(), &Extent1d::from_min_max(0.0, 4.0))
            .unwrap();
        let want = -10.47722557505166;
        assert!(
            (bx.min().z - want).abs() <= 16.0 * f64::EPSILON * want.abs(),
            "{}",
            bx.min().z
        );
    }

    /// (#17987) A rational extension through a pole is refused, as a stored weight that is
    /// not positive is: the quadratic with weights 1, 3, 1 on [0, 1] has
    /// `w = 1 + 4t - 4t^2`, zero at t = (1 + sqrt 2) / 2 = 1.207..., so over [0, 2] it has a
    /// pole. Over [0, 1] and [0, 1.2] there is none, and the search succeeds.
    #[test]
    fn a_rational_extension_through_a_pole_is_refused() {
        let c = out_of_bounds_quadratic(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [2.0, 0.0, 0.0]],
            Some(&[1.0, 3.0, 1.0]),
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let search = |hi: f64| {
            let mut pt = Vec3::UNDEF;
            c.add_turning_points(
                &Kernel::default(),
                &Extent1d::from_min_max(0.0, hi),
                &mut pt,
                &mut |_| {},
            )
        };
        let r = search(2.0);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        assert!(search(1.0).is_ok() && search(1.2).is_ok());
    }

    /// A rational quadratic in two Bezier segments (knots 0, 0, 0, 1, 1, 2, 2, 2). Over
    /// [0, 1] z is 5 at both ends and `5 + dz` at the middle control point, with weights
    /// `wa`, `wb`, `wa`; over [1, 2] it falls to 1 with weights `wa`. x and y vary on both.
    fn two_segment(wa: f64, wb: f64, dz: f64) -> Curve {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let pts = [
            [0.0, 0.0, 5.0],
            [0.5, 0.1, 5.0 + dz],
            [1.0, 0.0, 5.0],
            [1.5, 0.1, 3.0],
            [2.0, 0.0, 1.0],
        ];
        let w = [wa, wb, wa, wa, wa];
        let pw = pts
            .iter()
            .zip(w)
            .map(|(p, w)| CPoint::new(p[0] * w, p[1] * w, p[2] * w, w))
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        let nl = NlCurve::new(pw, 2, knots).unwrap();
        Curve::from(BSplineCurve::from_nurb(nl, 3, false))
    }

    /// The number of points [`Curve::add_turning_points`] adds over the natural interval.
    fn turning_calls(c: &Curve) -> Result<usize> {
        let mut calls = 0;
        let mut pt = Vec3::UNDEF;
        c.add_turning_points(
            &Kernel::default(),
            &c.natural_interval(),
            &mut pt,
            &mut |_| calls += 1,
        )?;
        Ok(calls)
    }

    /// (#17961 review) A segment whose z is constant, or constant to 1e-13 or 1e-10, under
    /// weight ratios 1e2, 1e3 and 1e5: the derivative's numerator is zero to within its
    /// rounding there, so its sign test never drops a piece. The search must still end
    /// after a few pieces, not tile the segment (2^19 ranges at ratio 1e2) or run out of
    /// subdivisions (`InvalidInput` from ratio 1e3), and the box reaches z's greatest value,
    /// `(X_0 + X_1) / (w_a + w_b)` at t = 1/2 (both 5 when `dz` is 0), to 4 ulp.
    #[test]
    fn a_flat_segment_under_heavy_weights_ends_in_a_few_pieces() {
        for (wa, wb) in [(1.0, 100.0), (1.0, 1000.0), (1e-3, 1.0), (1e-3, 100.0)] {
            for dz in [0.0, 1e-13, 1e-10] {
                let c = two_segment(wa, wb, dz);
                let calls = turning_calls(&c);
                assert!(
                    matches!(calls, Ok(n) if n <= 256),
                    "weights {wa} {wb} dz {dz}: {calls:?}"
                );
                let bx = c
                    .calculate_tight_bounding_box(&Kernel::default(), &c.natural_interval())
                    .unwrap();
                let peak = ((5.0 * wa) + (5.0 + dz) * wb) / (wa + wb);
                let top = bx.max().z;
                assert!(
                    (top - peak).abs() <= 4.0 * f64::EPSILON * peak,
                    "weights {wa} {wb} dz {dz}: {top} against {peak}"
                );
            }
        }
    }

    /// (#17961 review) An unclamped B-spline (uniform knots 0..5, degree 2, domain [2, 3])
    /// crawling along x as the first test's: its turning points reach z's peak 3/4 at
    /// t = 5/2 (`z = 1/2 + s - s^2`, `s = t - 2`) to 4 ulp, rather than refusing. (The whole
    /// box is not checked: `BSplineCurve` takes `[U_0, U_m]` as the natural interval, as
    /// upstream, so its own evaluation does not support unclamped knots.)
    #[test]
    fn an_unclamped_curves_turning_points_reach_its_peak() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.5e-7, 0.0, 1.0, NOW),
            CPoint::new(1e-7, 0.0, 0.0, NOW),
        ];
        let nl = NlCurve::new(pw, 2, vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0]).unwrap();
        let c = Curve::from(BSplineCurve::from_nurb(nl, 3, false));
        let ivl = Extent1d::from_min_max(2.0, 3.0);
        let mut top = f64::NEG_INFINITY;
        let mut pt = Vec3::UNDEF;
        c.add_turning_points(&Kernel::default(), &ivl, &mut pt, &mut |p| {
            top = top.max(p.z);
        })
        .unwrap();
        assert!((top - 0.75).abs() <= 4.0 * f64::EPSILON * 0.75, "{top}");
    }

    /// (#17961 review r2) Simple interior knots (0, 0, 0, 1, 2.3, 3.1, 4, 4, 4), so
    /// extraction inserts knots, under end weights 100 against `wl` = 1 or 1e-3 (weight
    /// ratios 1e2 and 1e5). z has a bump of `dz` (1e-10 or 1e-7) over [1, 2.3], whose
    /// three stored points all have weight `wl`, while x and y crawl at 1e-7, so the
    /// perpendicular analyses refuse it and the box's z max comes from the turning points.
    ///
    /// Over [1, 2.3] the weights are equal, so z is the quadratic of the stored `X / wl`.
    /// Its peak, from the stored f64 values in exact rational arithmetic (vertex
    /// `(c0 c2 - c1^2) / (c0 - 2 c1 + c2)` of its Bezier values), is, by `(wl, dz)`:
    /// 5.0000000000769230255 (1, 1e-10), 5.0000000000769229690 (1e-3, 1e-10),
    /// 5.0000000769230772023 (1, 1e-7) and 5.0000000769230773073 (1e-3, 1e-7); `peak` is
    /// the nearest f64. Every other span's hull stays under `5 + 0.61 dz`.
    /// The box must reach it to within the documented rule (b) bound for that span
    /// (`M = 5 + dz`, `rho = 1`, degree 2, `d <= MAX_DEPTH`; constants doubled to
    /// cover the second-order terms) plus the evaluation's rounding (two de Boor levels
    /// and a division) and `peak`'s, under `gamma_16 M`. While extraction's rounding was
    /// sized from the end weights, (1e-3, 1e-7) missed by 6.4e-10, over 300 times that.
    #[test]
    fn heavy_end_weights_do_not_widen_a_bumps_turning_point() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let k = Kernel::default();
        for (wl, dz, peak) in [
            (1.0, 1e-10, 5.000000000076923),
            (1e-3, 1e-10, 5.000000000076923),
            (1.0, 1e-7, 5.000000076923077),
            (1e-3, 1e-7, 5.000000076923078),
        ] {
            let pts = [
                [0.0, 0.0, 5.0],
                [0.5e-7, 0.1e-7, 5.0],
                [1.0e-7, 0.0, 5.0 + dz],
                [1.5e-7, 0.1e-7, 5.0 + 0.37 * dz],
                [2.0e-7, 0.0, 5.0],
                [2.5e-7, 0.1e-7, 1.0],
            ];
            let w = [100.0, wl, wl, wl, wl, 100.0];
            let pw = pts
                .iter()
                .zip(w)
                .map(|(p, w)| CPoint::new(p[0] * w, p[1] * w, p[2] * w, w))
                .collect();
            let knots = vec![0.0, 0.0, 0.0, 1.0, 2.3, 3.1, 4.0, 4.0, 4.0];
            let nl = NlCurve::new(pw, 2, knots).unwrap();
            let c = Curve::from(BSplineCurve::from_nurb(nl, 3, false));
            let m = 5.0 + dz;
            let u = f64::EPSILON / 2.0;
            let rule_b =
                8.0 * (2.0 * 14.0 * 2.0 + 2.0 * MAX_DEPTH as f64) * u * m + 4.0 * f64::EPSILON * m;
            let eval = gamma(16) * m;
            let top = c
                .calculate_tight_bounding_box(&k, &c.natural_interval())
                .unwrap()
                .max()
                .z;
            assert!(
                top >= peak - rule_b - eval && top <= peak + eval,
                "wl {wl} dz {dz}: {top} against {peak}, short by {}",
                peak - top
            );
        }
    }

    /// A cancelled kernel stops the search at its next poll: a numerator that is zero to
    /// within a large bound over a hull that is not flat is tiled, past `CANCEL_POLL`.
    #[test]
    fn a_cancelled_search_stops_at_its_poll() {
        let mut k = Kernel::default();
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        let piece = test_piece(vec![0.0, 0.0], 1.0);
        let (mut out, mut nodes) = (Vec::new(), 0);
        let r = isolate(&k, &piece, 0.0, 1.0, &mut nodes, &mut out);
        assert!(r.as_ref().is_err_and(SolidError::is_cancelled), "{r:?}");
        assert_eq!(nodes, CANCEL_POLL);
    }

    /// A node that overflows mid-search (coefficients near `f64::MAX`, halved into
    /// infinity) refuses instead of folding a NaN.
    #[test]
    fn an_overflowing_node_is_refused() {
        let piece = test_piece(vec![f64::MAX, f64::MAX, -f64::MAX], 0.0);
        let (mut out, mut nodes) = (Vec::new(), 0);
        let r = isolate(&Kernel::default(), &piece, 0.0, 1.0, &mut nodes, &mut out);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        // The per-node finite check refuses within the first halvings; without it the
        // search would run on to the MAX_NODES refusal instead.
        assert!(format!("{r:?}").contains("non-finite coefficient"), "{r:?}");
        assert!(nodes <= 2, "{nodes}");
    }

    /// The greatest z among the points `add_turning_points` adds for the quadratic with
    /// control points `pts`, all of weight `w`, over the clamped knots `t0, t0, t0, t1,
    /// t1, t1`. The knots are used as given (a borrowed NURB, whose knots are not fixed
    /// up), so a span narrower than the fix-up's tolerance stays.
    fn turning_top_z(pts: [[f64; 3]; 3], w: f64, t0: f64, t1: f64) -> f64 {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let pw = pts
            .iter()
            .map(|p| CPoint::new(p[0] * w, p[1] * w, p[2] * w, w))
            .collect();
        let nl = NlCurve::new(pw, 2, vec![t0, t0, t0, t1, t1, t1]).unwrap();
        let c = Curve::from(BSplineCurve::from_nurb(nl, 3, true));
        let mut top = f64::NEG_INFINITY;
        let mut pt = Vec3::UNDEF;
        c.add_turning_points(
            &Kernel::default(),
            &Extent1d::from_raw(t0, t1),
            &mut pt,
            &mut |p| top = top.max(p.z),
        )
        .unwrap();
        top
    }

    /// (#17961 review) Equal weights past `1e154` keep the change bound finite:
    /// `w_min^2` overflowed to infinity, `change` came out 0 and the whole span was kept
    /// as one range, whose ends (z = 0) miss the peak z = 5e-5 at t = 1/2. With weights 1
    /// and 1e155 the same curve's peak is found, to 4 ulp. (Coordinates stay under
    /// `1e-4`, so the numerator, about `|x| w^2`, stays finite.)
    #[test]
    fn huge_equal_weights_keep_the_peak() {
        let pts = [[0.0, 0.0, 0.0], [5e-5, 0.0, 1e-4], [1e-4, 0.0, 0.0]];
        for w in [1.0, 1e155] {
            let top = turning_top_z(pts, w, 0.0, 1.0);
            assert!(
                (top - 5e-5).abs() <= 4.0 * f64::EPSILON * 5e-5,
                "w {w}: {top}"
            );
        }
    }

    /// (#17961 review) Knots `2^52` and `2^52 + 2`: the span is two ulps of `t`
    /// wide, with the double `2^52 + 1` inside, where z peaks at 1/2. A two-ulp width test
    /// kept the whole span and added only its ends (z = 0); the range is now split until
    /// no double lies inside it, so the peak is added exactly.
    #[test]
    fn a_span_a_few_ulps_wide_keeps_its_interior_peak() {
        let pts = [[0.0, 0.0, 0.0], [0.5, 0.0, 1.0], [1.0, 0.0, 0.0]];
        let t0 = det::powi(2f64, 52);
        assert_eq!(turning_top_z(pts, 1.0, 0.0, 2.0), 0.5);
        assert_eq!(turning_top_z(pts, 1.0, t0, t0 + 2.0), 0.5);
    }

    /// Extraction of a span with full-multiplicity knots copies the stored values with no
    /// rounding; a span with simple knots carries a bound of its own values' size.
    #[test]
    fn extraction_bounds_are_local() {
        // Degree 2, span [1, 2] of knots .., 0, 1, 2, 3, ..: u = U_{j-1} ..= U_{j+2}.
        let got = bezier_points(
            &[(1e-3, 0.0), (2e-3, 0.0), (3e-3, 0.0)],
            &[0.0, 1.0, 2.0, 3.0],
            1.0,
            2.0,
        )
        .unwrap();
        let want = [1.5e-3, 2e-3, 2.5e-3];
        for (&(v, e), w) in got.iter().zip(want) {
            assert!(
                (v - w).abs() <= e && e <= 40.0 * f64::EPSILON * 3e-3,
                "{v} {e}"
            );
        }
        // Full multiplicity: knots 1, 1, 2, 2 around the span [1, 2].
        let got = bezier_points(
            &[(7.0, 0.0), (8.0, 0.0), (9.0, 0.0)],
            &[1.0, 1.0, 2.0, 2.0],
            1.0,
            2.0,
        )
        .unwrap();
        assert_eq!(got, vec![(7.0, 0.0), (8.0, 0.0), (9.0, 0.0)]);
    }

    /// An inverted interval is empty: nothing to add, and no panic.
    #[test]
    fn an_inverted_interval_adds_nothing() {
        let c = two_segment(1.0, 2.0, 1.0);
        let mut calls = 0;
        let mut pt = Vec3::UNDEF;
        let r = c.add_turning_points(
            &Kernel::default(),
            &Extent1d::from_raw(2.0, 0.0),
            &mut pt,
            &mut |_| calls += 1,
        );
        assert!(r.is_ok() && calls == 0, "{r:?} {calls}");
    }

    #[test]
    fn non_finite_coefficients_are_refused() {
        let piece = test_piece(vec![f64::NAN, 1.0], 0.0);
        let mut out = Vec::new();
        let mut nodes = 0;
        let r = isolate(&Kernel::default(), &piece, 0.0, 1.0, &mut nodes, &mut out);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
