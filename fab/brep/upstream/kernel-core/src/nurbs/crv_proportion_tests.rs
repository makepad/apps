
    use super::*;
    use crate::math::det;
    use crate::nurbs::crv_geom::ToleranceKind;

    fn curve(points: &[[f64; 3]], degree: usize) -> Curve {
        let pw: Vec<CPoint> = points
            .iter()
            .map(|p| CPoint::from_point(Vec3::new(p[0], p[1], p[2])))
            .collect();
        let n = pw.len();
        let mut knots = vec![0.0; degree + 1];
        for i in 1..n - degree {
            knots.push(i as f64 / (n - degree) as f64);
        }
        knots.extend(vec![1.0; degree + 1]);
        Curve::new(pw, degree, knots).unwrap()
    }

    fn cvs(c: &Curve) -> Vec<Vec3> {
        c.cpts().iter().map(|p| p.to_euclid()).collect()
    }

    /// A straight line 10 long made 5 longer at its end: the end at 15, the start where it was.
    #[test]
    fn a_line_grows_along_itself_from_its_pinned_start() {
        let line = curve(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]], 1);
        let (out, reached) = line.extend_keeping_proportion(5.0, CurveEnd::End).unwrap();
        assert!((reached - 15.0).abs() < 1e-6, "{reached}");
        let p = cvs(&out);
        assert!(
            (p[0] - Vec3::ZERO).length() < 1e-12
                && (p[1] - Vec3::new(15.0, 0.0, 0.0)).length() < 1e-6,
            "{p:?}"
        );
    }

    /// A straight cubic with CVs at x = 0, 1, 3 and 6 made 3 longer at its end: the CVs at
    /// 0, 1.5, 4.5 and 9, each at its share of the polygon as before, the knots kept.
    #[test]
    fn a_straight_cubic_keeps_each_cvs_share_of_its_polygon() {
        let c = curve(
            &[
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [3.0, 0.0, 0.0],
                [6.0, 0.0, 0.0],
            ],
            3,
        );
        let (out, reached) = c.extend_keeping_proportion(3.0, CurveEnd::End).unwrap();
        assert!((reached - 9.0).abs() < 1e-6, "{reached}");
        assert_eq!(out.knots(), c.knots());
        let p = cvs(&out);
        for (got, x) in p.iter().zip([0.0, 1.5, 4.5, 9.0]) {
            assert!((*got - Vec3::new(x, 0.0, 0.0)).length() < 1e-6, "{p:?}");
        }
    }

    /// A curved cubic made 3 longer: the same count and knots, the start CV fixed, the arc
    /// length 3 more.
    #[test]
    fn a_curved_cubic_grows_by_the_length_asked() {
        let c = curve(
            &[
                [0.0, 0.0, 0.0],
                [2.0, 3.0, 0.0],
                [6.0, 3.0, 0.0],
                [9.0, 0.0, 0.0],
            ],
            3,
        );
        let before = c
            .arc_length(0.0, 1.0, 1e-9, ToleranceKind::Relative)
            .unwrap();
        let (out, reached) = c.extend_keeping_proportion(3.0, CurveEnd::End).unwrap();
        assert!((reached - before - 3.0).abs() < 1e-6, "{before} {reached}");
        assert_eq!(out.knots(), c.knots());
        let (old, new) = (cvs(&c), cvs(&out));
        assert_eq!(old.len(), new.len());
        assert!((old[0] - new[0]).length() < 1e-12, "the start stays");
    }

    /// Grown at its start, the end stays.
    #[test]
    fn grown_at_its_start_the_end_stays() {
        let c = curve(
            &[
                [0.0, 0.0, 0.0],
                [2.0, 3.0, 0.0],
                [6.0, 3.0, 0.0],
                [9.0, 0.0, 0.0],
            ],
            3,
        );
        let (out, _) = c.extend_keeping_proportion(2.0, CurveEnd::Start).unwrap();
        let (old, new) = (cvs(&c), cvs(&out));
        assert!((old[3] - new[3]).length() < 1e-12, "the end stays");
        assert!((new[0] - old[0]).length() > 1.0, "the start moves out");
    }

    #[test]
    fn bad_lengths_and_polygons_are_refused() {
        let c = curve(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]], 1);
        assert!(c.extend_keeping_proportion(0.0, CurveEnd::End).is_err());
        assert!(c
            .extend_keeping_proportion(f64::NAN, CurveEnd::End)
            .is_err());
        let point = curve(&[[1.0, 1.0, 1.0], [1.0, 1.0, 1.0]], 1);
        assert!(point.extend_keeping_proportion(1.0, CurveEnd::End).is_err());
    }

    fn length_of(c: &Curve) -> f64 {
        let (lo, hi) = (c.knots()[0], *c.knots().last().unwrap());
        c.arc_length(lo, hi, 1e-10, ToleranceKind::Relative)
            .unwrap()
    }

    /// The outcome of growing `c` by `dist` at `end`: an extension whose growth in arc length is
    /// the length asked, by a certified enclosure of both curves' lengths within the acceptance
    /// tolerance and by the measured lengths, or the named refusal. Panics on anything else.
    fn check(c: &Curve, dist: f64, end: CurveEnd, what: &str) -> bool {
        match c.extend_keeping_proportion(dist, end) {
            Ok((out, reached)) => {
                let before = length_of(c);
                let target = before + dist;
                // the certified margin, relative to the growth asked
                let tol = ACCEPT_TOL * dist;
                // the measured lengths, each to the quadrature's 1e-10 of itself
                let measured = tol + 1e-10 * (before + target);
                let after = length_of(&out);
                assert!(
                    (after - target).abs() <= measured,
                    "{what}: measured {after}, asked {target} (reported {reached})"
                );
                assert!(
                    (reached - target).abs() <= measured,
                    "{what}: reported {reached}"
                );
                let width = 0.25 * tol;
                let old = length_enclosure(c, width).unwrap().unwrap();
                let new = length_enclosure(&out, width).unwrap().unwrap();
                assert!(
                    new.0 - old.1 >= dist - tol && new.1 - old.0 <= dist + tol,
                    "{what}: certified growth [{}, {}] for {dist}",
                    new.0 - old.1,
                    new.1 - old.0
                );
                assert_eq!(out.knots(), c.knots(), "{what}");
                true
            }
            Err(SolidError::ExtendRefused {
                refusal: ExtendRefusal::LengthNotMet,
                ..
            }) => false,
            Err(e) => panic!("{what}: {e:?}"),
        }
    }

    /// #16635: a hooked cubic (the polygon turns back at its end) grown by 0.5 and by 3. The
    /// stretch slides the points round the hook, so the length first falls as the stretch grows;
    /// it was returned as Ok at 8.77 and 7.53, short of the 10.35 and 12.85 asked (even shorter
    /// than the curve). Now each reaches the length asked, certified.
    #[test]
    fn a_hooked_cubic_grows_by_the_length_asked() {
        let c = curve(
            &[
                [0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0],
                [10.0, 0.1, 0.0],
                [9.0, 0.1, 0.0],
            ],
            3,
        );
        assert!((length_of(&c) - 9.848_846_342_765_029).abs() < 1e-9);
        for dist in [0.5, 3.0] {
            assert!(
                check(&c, dist, CurveEnd::End, &format!("hook {dist}")),
                "hook {dist}: refused"
            );
        }
    }

    /// A deterministic sweep (fixed seed): straight, curved and nearly degenerate polygons of
    /// degree 1 to 3, grown at either end by lengths from a hundredth of the curve to three
    /// times it. Every Ok has the length asked (certified and measured); every other outcome is
    /// the named refusal. On main a quarter of the Ok results were short or long.
    #[test]
    fn every_extension_reaches_the_length_asked_or_is_refused() {
        let mut state: u64 = 0x0005_eed1_6635_u64;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((state >> 11) as f64) / ((1u64 << 53) as f64)
        };
        let mut polygons: Vec<(Vec<[f64; 3]>, usize, &str)> = vec![
            (
                vec![[0.0, 0.0, 0.0], [5.0, 0.0, 0.0], [7.0, 0.0, 0.0]],
                2,
                "straight",
            ),
            (
                vec![
                    [0.0, 0.0, 0.0],
                    [2.0, 3.0, 0.0],
                    [6.0, 3.0, 1.0],
                    [9.0, 0.0, 0.0],
                ],
                3,
                "curved",
            ),
            (
                vec![
                    [0.0, 0.0, 0.0],
                    [1.0, 1e-9, 0.0],
                    [2.0, 0.0, 0.0],
                    [3.0, 1e-9, 0.0],
                ],
                3,
                "nearly straight",
            ),
            (
                vec![
                    [0.0, 0.0, 0.0],
                    [1e-6, 0.0, 0.0],
                    [1e-6, 1e-6, 0.0],
                    [5.0, 0.0, 0.0],
                ],
                3,
                "a tiny first leg",
            ),
        ];
        for k in 0..40 {
            let degree = 1 + k % 3;
            let n = degree + 1 + (k % 4);
            let pts: Vec<[f64; 3]> = (0..n)
                .map(|_| {
                    [
                        20.0 * next() - 10.0,
                        20.0 * next() - 10.0,
                        4.0 * next() - 2.0,
                    ]
                })
                .collect();
            polygons.push((pts, degree, "random"));
        }
        let (mut built, mut refused) = (0, 0);
        for (i, (pts, degree, kind)) in polygons.iter().enumerate() {
            let c = curve(pts, *degree);
            let l = length_of(&c);
            for share in [0.01, 0.3, 3.0] {
                for end in [CurveEnd::Start, CurveEnd::End] {
                    let what = format!("{kind} {i} share {share} {end:?}");
                    if check(&c, share * l, end, &what) {
                        built += 1;
                    } else {
                        eprintln!("refused: {what}");
                        refused += 1;
                    }
                }
            }
        }
        eprintln!("sweep: built {built}, refused {refused}");
        // every case is decided; most build
        assert!(built > 10 * refused, "built {built}, refused {refused}");
    }

    /// A rational quarter circle grown by 1, at either end: certified and the length asked (the
    /// control polygon bounds a rational piece too, so its enclosure converges at second order).
    #[test]
    fn a_rational_arc_reaches_the_length_asked() {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let pw = vec![
            CPoint::weighted(Vec3::new(1.0, 0.0, 0.0), 1.0),
            CPoint::weighted(Vec3::new(1.0, 1.0, 0.0), h),
            CPoint::weighted(Vec3::new(0.0, 1.0, 0.0), 1.0),
        ];
        let arc = Curve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        for end in [CurveEnd::Start, CurveEnd::End] {
            assert!(check(&arc, 1.0, end, "arc"), "arc {end:?}: refused");
        }
    }

    /// A growth of 1e-6 on a curve about 1100 long (the curved cubic scaled by 100). The margin
    /// is `1e-7` of the growth, `1e-13`, below the rounding of a length near 1100 (`gamma(2)`
    /// of it, about `5e-13`), so no extension can be certified and it is refused. A margin
    /// relative to the whole length (`1e-4` here) would accept the curve unchanged.
    #[test]
    fn a_tiny_growth_on_a_long_curve_is_refused_not_skipped() {
        let c = curve(
            &[
                [0.0, 0.0, 0.0],
                [200.0, 300.0, 0.0],
                [600.0, 300.0, 100.0],
                [900.0, 0.0, 0.0],
            ],
            3,
        );
        assert!(length_of(&c) > 1000.0);
        for end in [CurveEnd::Start, CurveEnd::End] {
            assert!(!check(&c, 1e-6, end, "tiny"), "tiny {end:?}: built");
        }
        // a growth the lengths do resolve is built
        assert!(check(&c, 100.0, CurveEnd::End, "long"), "long: refused");
    }

    /// The enclosure is the closed form: a straight cubic of length 6 (CVs at x 0, 1, 3, 6),
    /// a quarter circle of radius 1 and a parabola's arc lie inside their enclosures.
    #[test]
    fn the_length_enclosure_holds_closed_forms() {
        let c = curve(
            &[
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [3.0, 0.0, 0.0],
                [6.0, 0.0, 0.0],
            ],
            3,
        );
        let (lo, hi) = length_enclosure(&c, 1e-9).unwrap().unwrap();
        assert!(lo <= 6.0 && 6.0 <= hi && hi - lo <= 1e-9, "{lo} {hi}");
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let pw = vec![
            CPoint::weighted(Vec3::new(1.0, 0.0, 0.0), 1.0),
            CPoint::weighted(Vec3::new(1.0, 1.0, 0.0), h),
            CPoint::weighted(Vec3::new(0.0, 1.0, 0.0), 1.0),
        ];
        let arc = Curve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        let quarter = std::f64::consts::FRAC_PI_2;
        let (lo, hi) = length_enclosure(&arc, 1e-8).unwrap().unwrap();
        assert!(
            lo <= quarter && quarter <= hi && hi - lo <= 1e-8,
            "{lo} {hi}"
        );
        // the parabola y = x^2 over [0, 1], its speed varying: (2 sqrt 5 + asinh 2) / 4
        let parabola = curve(&[[0.0, 0.0, 0.0], [0.5, 0.0, 0.0], [1.0, 1.0, 0.0]], 2);
        let exact = (2.0 * 5.0_f64.sqrt() + det::asinh(2.0_f64)) / 4.0;
        let (lo, hi) = length_enclosure(&parabola, 1e-10).unwrap().unwrap();
        assert!(
            lo <= exact && exact <= hi && hi - lo <= 1e-10,
            "{lo} {exact} {hi}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
