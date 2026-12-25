
    use super::*;

    /// #27212: the hull points of a piece, read from the control points about it alone, are
    /// those of the whole curve split at the piece's ends, to the last bit: at degrees 1 to 5,
    /// rational and not, with knots repeated up to the degree and once past it, for pieces
    /// between, at and across knots, at either end of the domain and over all of it. Pieces of
    /// no length and pieces past the domain are refused by both.
    #[test]
    fn a_pieces_hull_is_the_whole_curves_split_at_its_ends() {
        // the whole curve split at the piece's ends, wherever they lie
        fn whole(cur: &Curve, lo: f64, hi: f64) -> Option<Vec<Vec3>> {
            let (first, last) = cur.param_bounds();
            if lo < first || hi > last {
                return None;
            }
            let mut piece = cur.clone();
            if lo > first {
                piece = crv_split(&piece, lo).ok()?.1;
            }
            if hi < last {
                piece = crv_split(&piece, hi).ok()?.0;
            }
            if !is_clamped(piece.knots(), piece.degree()) {
                return None;
            }
            piece.cpts().iter().map(|&c| hull_point(c)).collect()
        }
        let (mut certain, mut refused) = (0, 0);
        for p in 1..=5_usize {
            for rational in [false, true] {
                let mut knots = vec![0.0; p + 1];
                for i in 1..=12_u32 {
                    // multiplicities 1 to p + 1 in turn, uneven spans
                    let m = 1 + (i as usize) % (p + 1);
                    let u = f64::from(i) + 0.1 * f64::from(i * i % 7);
                    knots.extend(std::iter::repeat_n(u, m));
                }
                knots.extend(vec![14.0; p + 1]);
                let points = (0..knots.len() - p - 1)
                    .map(|i| {
                        let i = i as f64;
                        let w = if rational { 1.0 + 0.3 * (i % 3.0) } else { NOW };
                        CPoint::new(i * 1.7, (i * i) % 11.0 - 5.3, 0.3 * (i % 5.0), w)
                    })
                    .collect();
                let cur = Curve::new(points, p, knots.clone()).unwrap();
                let mut at = vec![-0.5, 14.5, 0.05, 13.99];
                at.extend(knots.iter().copied());
                at.extend(knots.windows(2).map(|w| 0.7 * w[0] + 0.3 * w[1]));
                at.sort_by(f64::total_cmp);
                at.dedup();
                let pieces = CrvPieces::new(&cur).unwrap();
                for (i, &lo) in at.iter().enumerate() {
                    for &hi in &at[i..] {
                        let want = whole(&cur, lo, hi);
                        let got = pieces.hull_points(&Extent1d::from_min_max(lo, hi));
                        let got = got.map(|g| g.into_iter().map(|(q, _)| q).collect::<Vec<_>>());
                        assert_eq!(got, want, "degree {p}, [{lo}, {hi}]");
                        if want.is_some() {
                            certain += 1;
                        } else {
                            refused += 1;
                        }
                    }
                }
            }
        }
        assert!(certain > 2000 && refused > 200, "{certain}, {refused}");
    }

    /// #27212: a piece of a curve of many control points is read from those about it: a cubic
    /// of 20000 points gives a piece inside one span its 4 points from a part of the curve of
    /// at most 3 p + 2 points, wherever it lies.
    #[test]
    fn a_piece_reads_only_the_points_about_it() {
        let (p, n) = (3_usize, 20_000_u32);
        let mut knots = vec![0.0; p];
        knots.extend((0..=n - 3).map(f64::from));
        knots.extend(vec![f64::from(n - 3); p]);
        let points = (0..n)
            .map(|i| CPoint::new(f64::from(i), f64::from(i % 2), 0.0, NOW))
            .collect();
        let cur = Curve::new(points, p, knots).unwrap();
        let pieces = CrvPieces::new(&cur).unwrap();
        for lo in [0.25, 7.5, 9_999.5, f64::from(n - 4) + 0.25] {
            let part = pieces.about(lo, lo + 0.25).unwrap();
            assert!(part.cpts().len() <= 3 * p + 2, "{}", part.cpts().len());
            let hull = pieces
                .hull_points(&Extent1d::from_min_max(lo, lo + 0.25))
                .unwrap();
            assert_eq!(hull.len(), p + 1);
        }
    }

    /// Knots the constructors' fix-up would move are named, the first pair first: knots closer
    /// than the scaled zero that differ in their bits (merged), distinct knots closer than the
    /// parameter tolerance (spread); knots it keeps, a repeated knot and knots exactly the
    /// tolerance apart, are not.
    #[test]
    fn knots_the_fix_up_would_move_are_named() {
        let tol = crate::math::EFF_ZERO_PARAM;
        assert_eq!(
            knots_fixup_would_move(&[0.0, 0.0, 0.5, 0.5, 1.0, 1.0], tol),
            None
        );
        assert_eq!(
            knots_fixup_would_move(&[0.0, 0.0, 0.5, 0.5 + 2e-8, 1.0, 1.0], tol),
            None
        );
        assert_eq!(
            knots_fixup_would_move(&[0.0, 0.0, 0.5, 0.5 + 1e-9, 1.0, 1.0], tol),
            Some([0.5, 0.5 + 1e-9])
        );
        assert_eq!(
            knots_fixup_would_move(&[0.0, 0.0, 0.5, 0.5 + 1e-14, 1.0, 1.0], tol),
            Some([0.5, 0.5 + 1e-14])
        );
        assert_eq!(
            knots_fixup_would_move(&[-0.0, 0.0, 1.0, 1.0], tol),
            Some([-0.0, 0.0])
        );
        assert_eq!(knots_fixup_would_move(&[], tol), None);
        let bits = |k: &[f64]| k.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        for knots in [
            vec![0.0, 0.0, 0.5, 0.5 + 2e-8, 1.0, 1.0],
            vec![0.0, 0.0, 0.3, 0.3, 0.3, 1.0, 1.0],
        ] {
            let mut fixed = knots.clone();
            fixup_knot_vector(&mut fixed, tol);
            assert_eq!(bits(&fixed), bits(&knots), "{knots:?}");
        }
        let close = vec![0.0, 0.0, 0.5, 0.5 + 1e-9, 1.0, 1.0];
        let mut moved = close.clone();
        fixup_knot_vector(&mut moved, tol);
        assert_ne!(moved, close, "the fix-up spreads knots 1e-9 apart");
    }

    fn line(p: usize) -> Curve {
        // Degree p Bezier along x from 0 to p.
        let pw = (0..=p)
            .map(|i| CPoint::new(i as f64, 0.0, 0.0, NOW))
            .collect();
        let mut u = vec![0.0; p + 1];
        u.extend(vec![1.0; p + 1]);
        Curve::new(pw, p, u).unwrap()
    }

    fn cubic() -> Curve {
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 2.0, 0.0, NOW),
            CPoint::new(2.0, -1.0, 1.0, NOW),
            CPoint::new(3.0, 0.5, 0.0, NOW),
            CPoint::new(4.0, 1.0, 2.0, NOW),
            CPoint::new(5.0, 0.0, 0.0, NOW),
        ];
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.3, 0.6, 1.0, 1.0, 1.0, 1.0];
        Curve::new(pw, 3, u).unwrap()
    }

    /// The acceleration bound refuses a curve whose divided differences underflow, or
    /// are not finite, instead of returning a bound that lost them. The parabola
    /// `(0,0,0), (1,1,0), (2,0,0)` on `[0, L]` has `|c''| = 4 / L^2`. With `L = 1e200`
    /// that underflows to 0, and the curve-end move then certified a stretch 0.5 from its
    /// chord at tolerance 0.01. A coordinate range of 2e308 overflows the difference.
    #[test]
    fn accel_bound_refuses_underflow_and_overflow() {
        let parabola = |l: f64, x: [f64; 3]| {
            let pw = vec![
                CPoint::new(x[0], 0.0, 0.0, NOW),
                CPoint::new(x[1], 1.0, 0.0, NOW),
                CPoint::new(x[2], 0.0, 0.0, NOW),
            ];
            Curve::new(pw, 2, vec![0.0, 0.0, 0.0, l, l, l]).unwrap()
        };
        let whole = |l: f64| Extent1d::from_min_max(0.0, l);
        let a = crv_accel_bound(&parabola(1.0, [0.0, 1.0, 2.0]), &whole(1.0)).unwrap();
        assert!((4.0..4.0 * (1.0 + 1e-12)).contains(&a), "{a}");
        let a = crv_accel_bound(&parabola(1e60, [0.0, 1.0, 2.0]), &whole(1e60)).unwrap();
        assert!(a >= 4e-120, "{a}");
        assert_eq!(
            crv_accel_bound(&parabola(1e200, [0.0, 1.0, 2.0]), &whole(1e200)),
            None
        );
        let wide = parabola(1.0, [-1e308, 1e300, 1e308]);
        assert_eq!(crv_accel_bound(&wide, &whole(1.0)), None);
    }

    #[test]
    fn knots_and_multiplicities() {
        let c = cubic();
        let (k, mlt) = get_knots(&c.knot_vector().unwrap(), None);
        assert_eq!(k, vec![0.0, 0.3, 0.6, 1.0]);
        assert_eq!(mlt, vec![4, 1, 1, 4]);
        let ivl = Extent1d::from_min_max(0.2, 0.7);
        let (k, mlt) = get_knots(&c.knot_vector().unwrap(), Some(&ivl));
        assert_eq!(k, vec![0.3, 0.6]);
        assert_eq!(mlt, vec![1, 1]);
    }

    #[test]
    fn fixup_skip_matches_the_full_pass() {
        // knot vectors near every branch of the fix-up: equal knots (and -0.0 against
        // 0.0), pairs under the scaled zero, pairs under and over the spread tolerance,
        // NaN, reversed knots, one knot; then each vector the full pass made, which the
        // skip must leave exactly as a second full pass leaves it
        let tol = 1e-6;
        let mut cases: Vec<Vec<f64>> = vec![
            vec![],
            vec![0.5],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![-0.0, 0.0, 0.5, 1.0, 1.0],
            vec![0.0, 0.0, 0.5, 0.5 + 1e-13, 0.5 + 1e-9, 1.0, 1.0],
            vec![0.0, 0.0, 0.5, 0.5 + 0.9e-6, 1.0, 1.0],
            vec![0.0, 0.0, 0.5, 0.5 + 1.01e-6, 1.0, 1.0],
            vec![0.0, 0.0, 1e-7, 1.0, 1.0],
            vec![0.0, 0.0, 1.0 - 1e-7, 1.0, 1.0],
            vec![0.0, f64::NAN, 1.0],
            vec![1.0, 0.5, 0.0],
            vec![1e12, 1e12, 1e12 + 1e-4, 2e12],
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..2000 {
            let mut k = vec![0.0; 4];
            let n = 4 + (seed % 8) as usize;
            let mut u = 0.0;
            for _ in 0..n {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                // steps of 0, ~1e-17, ~1e-7, ~1e-6 and ~0.1
                let step = [0.0, 1e-17, 1e-7, 1.005e-6, 0.1][(seed % 5) as usize];
                u += step * (1.0 + (seed >> 40) as f64 / (1u64 << 24) as f64);
                k.push(u);
            }
            k.extend([u; 3]);
            cases.push(k);
        }
        let fixed: Vec<Vec<f64>> = cases
            .iter()
            .map(|k| {
                let mut f = k.clone();
                fixup_knot_vector_full(&mut f, tol, false);
                f
            })
            .collect();
        cases.extend(fixed);
        let bits = |k: &[f64]| k.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let mut skipped = 0;
        for k in &cases {
            let (mut full, mut fast) = (k.clone(), k.clone());
            let full_same = fixup_knot_vector_full(&mut full, tol, true);
            let fast_same = fixup_knot_vector_impl(&mut fast, tol, true);
            assert_eq!(bits(&full), bits(&fast), "{k:?}");
            assert_eq!(full_same, fast_same, "{k:?}");
            if let (Some(a), Some(b)) = (k.first(), k.last()) {
                if knots_already_fixed(k, tol, scaled_zero2(a, b)) {
                    skipped += 1;
                    assert_eq!(bits(&full), bits(k), "skipped but changed: {k:?}");
                }
            }
        }
        assert!(skipped > 500, "{skipped}");
    }

    #[test]
    fn a_curve_fixed_up_in_place_matches_the_slice_fix_up_and_keeps_shared_knots() {
        // degree 2 curves over knot vectors with interior pairs under the scaled zero,
        // under the spread tolerance and over it: the curve fix-up gives the slice
        // fix-up's knots and answer bit for bit, and a copy whose knots it leaves alone
        // keeps the source's knot storage (the slice fix-up copies it first)
        let p = 2;
        let interiors: [&[f64]; 5] = [
            &[],
            &[0.5],
            &[0.25, 0.5, 0.75],
            &[0.5, 0.5 + 1e-13],
            &[0.3, 0.5, 0.5 + 1e-9, 0.7],
        ];
        let bits = |k: &[f64]| k.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let (mut kept_count, mut copied_count) = (0, 0);
        for interior in interiors {
            let mut u = vec![0.0; p + 1];
            u.extend_from_slice(interior);
            u.extend(vec![1.0; p + 1]);
            let pw = (0..u.len() - p - 1)
                .map(|i| CPoint::new(i as f64, (i % 2) as f64, 0.0, NOW))
                .collect();
            let src = Curve::new(pw, p, u).unwrap();
            for tol in [EFF_ZERO, 1e-6] {
                for collect_source in [false, true] {
                    let mut old = copy_nurb_curve(&src);
                    let old_same = fixup_knot_vector_impl(old.knots_mut(), tol, collect_source);
                    let mut new = copy_nurb_curve(&src);
                    let new_same = fixup_curve_knots(&mut new, tol, collect_source);
                    assert_eq!(bits(old.knots()), bits(new.knots()), "{interior:?} {tol}");
                    assert_eq!(old_same, new_same, "{interior:?} {tol}");
                    assert_eq!(old.cpts(), new.cpts(), "{interior:?} {tol}");
                    let kept = core::ptr::eq(src.knots().as_ptr(), new.knots().as_ptr());
                    if kept {
                        kept_count += 1;
                    } else {
                        assert_ne!(bits(src.knots()), bits(new.knots()), "{interior:?} {tol}");
                        copied_count += 1;
                    }
                }
            }
        }
        assert!(
            kept_count >= 10 && copied_count >= 4,
            "{kept_count} {copied_count}"
        );
    }

    /// Breaks closer together than the spread is wide: spreading them a pair at a time moves
    /// a knot past the next one or past the end, so they stay as they are.
    #[test]
    fn fixup_never_makes_knots_step_back() {
        // Degree 2: two double breaks 1.67e-9 apart, the second 1.67e-9 before the end.
        let (a, b) = (0.999_999_996_664_107_5, 0.999_999_998_332_053_8);
        let quadratic = vec![0.0, 0.0, 0.0, a, a, b, b, 1.0, 1.0, 1.0];
        // Degree 3: five triple breaks 2.2e-9 apart at each end.
        let mut cubic = vec![0.0; 4];
        for i in 1..=5 {
            cubic.extend([f64::from(i) * 2.2e-9; 3]);
        }
        for i in (1..=5).rev() {
            cubic.extend([1.0 - f64::from(i) * 2.2e-9; 3]);
        }
        cubic.extend([1.0; 4]);
        for knots in [quadratic, cubic] {
            let mut fixed = knots.clone();
            fixup_knot_vector(&mut fixed, 1.2e-8);
            assert_eq!(fixed, knots);
        }
    }

    #[test]
    fn fixup_spreads_close_knots() {
        let mut k = vec![0.0, 0.0, 0.5, 0.5 + 1e-13, 0.5 + 1e-9, 1.0, 1.0];
        fixup_knot_vector(&mut k, 1e-6);
        assert_eq!(k[2], k[3]);
        assert!(k[4] - k[3] > 1e-6);
        assert_eq!(k[0], 0.0);
        assert_eq!(k[6], 1.0);
    }

    /// A trim whose last span is shorter than the scaled zero of its end knots (a hole's
    /// trim on a plane of NIST `nist_ftc_09_asme1_rd.stp` #5384, solidcore#3387): the
    /// knot fix-up makes the span's end knots one with the knot 2 before it, which then
    /// repeats five times at degree 2. The two control points that bore only on the span
    /// go with two of those knots, so 2 repeats degree + 1 times, and the curve is the
    /// fixed-up one, bit for bit, on every span the fixed-up one has.
    #[test]
    fn a_span_the_fixup_empties_loses_its_control_points() {
        let e = 1.282_418_615_744_518_3e-12;
        let d = 2.000_000_000_001_278_5;
        let pw: Vec<CPoint> = [
            [
                71.959_728_485_207_44,
                5.653_398_447_428_232,
                0.999_999_999_999_248_8,
            ],
            [
                49.891_024_484_297_68,
                3.005_368_878_934_202,
                0.707_106_781_186_923_2,
            ],
            [69.153_398_447_429_95, 5.653_398_447_435_025, 1.0],
            [
                47.906_649_484_272_99,
                4.989_743_878_930_806,
                std::f64::consts::FRAC_1_SQRT_2,
            ],
            [69.153_398_447_429_95, 8.459_728_485_269_135, 1.0],
            [
                69.153_398_447_405_32,
                8.459_728_485_267_236,
                0.999_999_999_999_625_5,
            ],
            [
                69.153_398_447_380_7,
                8.459_728_485_265_337,
                0.999_999_999_999_251,
            ],
        ]
        .iter()
        .map(|&[x, y, w]| CPoint::new(x, y, NOZ, w))
        .collect();
        let source = Curve::new(pw.clone(), 2, vec![e, e, e, 1.0, 1.0, 2.0, 2.0, d, d, d]).unwrap();
        let mut knots_only = source.knots().to_vec();
        fixup_knot_vector(&mut knots_only, EFF_ZERO);
        assert_eq!(knots_only, [e, e, e, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0, 2.0]);
        let fixed_up = Curve::new(pw.clone(), 2, knots_only).unwrap();
        let mut c = fixed_up.clone();
        assert!(drop_empty_basis(&mut c));
        assert_eq!(c.knots(), [e, e, e, 1.0, 1.0, 2.0, 2.0, 2.0]);
        assert_eq!(c.cpts(), &pw[..5]);
        for t in [0.25, 0.5, 1.0, 1.5, 1.999] {
            assert_eq!(
                crv_eval(&c, t, Side::Left).unwrap(),
                crv_eval(&fixed_up, t, Side::Left).unwrap(),
                "t = {t}"
            );
        }
        // nothing to drop: a curve whose knots repeat at most degree + 1 times stays
        let mut kept = c.clone();
        assert!(!drop_empty_basis(&mut kept));
        assert_eq!(kept.knots(), c.knots());
    }

    /// Runs longer than degree + 1 at the start and inside: at degree 2, knot 0 four times
    /// leaves `N_0` no support (`u_0 = u_3`) and knot 2 four times `N_5` (`u_5 = u_8`).
    /// `P_0` and `P_5` go with one knot of each run; the curve is the same on both sides of
    /// each run's knot.
    #[test]
    fn runs_at_the_start_and_inside_lose_their_dead_points() {
        let pw: Vec<CPoint> = (0..9)
            .map(|i| {
                let x = f64::from(i);
                CPoint::new(x, x * x - 3.0 * x, 1.0 - 0.1 * x, NOW)
            })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0, 2.0, 3.0, 3.0, 3.0];
        let source = Curve::new(pw.clone(), 2, knots).unwrap();
        let mut c = source.clone();
        assert!(drop_empty_basis(&mut c));
        assert_eq!(
            c.knots(),
            [0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0, 3.0, 3.0, 3.0]
        );
        let want: Vec<CPoint> = [1, 2, 3, 4, 6, 7, 8].iter().map(|&i| pw[i]).collect();
        assert_eq!(c.cpts(), &want[..]);
        for t in [0.25, 0.5, 1.0, 1.5, 1.999, 2.0, 2.5, 2.999] {
            for side in [Side::Left, Side::Right] {
                assert_eq!(
                    crv_eval(&c, t, side).unwrap(),
                    crv_eval(&source, t, side).unwrap(),
                    "t = {t}"
                );
            }
        }
    }

    /// Regression (UB-33, smlib#79 2391302, solidcore#2273): `der == MAX_DERIV` is
    /// accepted by upstream and fits `MAX_DERIV + 1` rows. The Bezier curve with
    /// control points `(0,0,0,0,0,1)` is `x(t) = t^5`, so `C^(k)(0.5) = 5!/(5-k)! t^(5-k)`.
    #[test]
    fn derivs_up_to_max_deriv_fit_their_rows() {
        // Homogeneous points `(w X, w)`: a constant weight 2 is rational, the same curve.
        let mk = |w: f64| {
            let pw: Vec<CPoint> = (0..6)
                .map(|i| CPoint::new(if i == 5 { w.max(1.0) } else { 0.0 }, 0.0, 0.0, w))
                .collect();
            let knots = vec![0.0; 6].into_iter().chain(vec![1.0; 6]).collect();
            Curve::new(pw, 5, knots).unwrap()
        };
        let want = [0.03125, 0.3125, 2.5, 15.0, 60.0, 120.0];
        for w in [NOW, 2.0] {
            let c = mk(w);
            let d = crv_derivs(&c, 0.5, Side::Left, MAX_DERIV).unwrap();
            assert_eq!(d.len(), MAX_DERIV + 1);
            for (k, w) in want.iter().enumerate() {
                assert!((d[k].x - w).abs() <= 1e-12 * w, "k = {k}: {}", d[k].x);
            }
            assert!(crv_derivs(&c, 0.5, Side::Left, MAX_DERIV + 1).is_err());
        }
    }

    #[test]
    fn eval_at_nan_below_p_plus_one_control_points_is_sm_err() {
        // An edge whose limits were never set: degree 3, 2 control points, every
        // knot 1e20. At u = NaN the span search stops at span 2 < p, where upstream
        // reads Pw[-1].
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 0.0, 0.0, NOW),
        ];
        let c = Curve::new(pw, 3, vec![1e20; 6]).unwrap();
        let knt = c.knot_vector().unwrap();
        assert_eq!(basis_eval(&knt, 3, f64::NAN, Side::Left).unwrap().span, 2);
        for side in [Side::Left, Side::Right] {
            match crv_eval(&c, f64::NAN, side) {
                Err(e) => {
                    assert_eq!(e.operation(), OP_CEVAL);
                    assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
                    assert_eq!(e.entity(), None);
                    assert!(!e.is_nurbs_failure());
                    assert_eq!(
                        e.nurbs_failure(),
                        Some(&NurbsFailure::BSpline(BSplineFailure::ControlPointsShort {
                            span: 2,
                            degree: 3,
                            count: 2,
                        }))
                    );
                    assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn eval_matches_derivs() {
        let c = cubic();
        assert!(crv_eval(&c, 0.0, Side::Left).is_err());
        assert!(crv_eval(&c, 1.0, Side::Right).is_err());
        for &u in &[0.1, 0.3, 0.45, 0.6, 0.9] {
            let p = crv_eval(&c, u, Side::Left).unwrap();
            let d = crv_derivs(&c, u, Side::Left, 2).unwrap();
            assert!((p - d[0]).length() < 1e-12, "u = {u}");
        }
        assert!(crv_derivs(&c, 0.5, Side::Left, MAX_DERIV + 1).is_err());
    }

    #[test]
    fn bezier_segments_reproduce_curve() {
        let c = cubic();
        let segs = create_bez_segments(&c).unwrap();
        assert_eq!(segs.len(), 3);
        for s in &segs {
            let (a, b) = s.param_bounds();
            let um = 0.5 * (a + b);
            let ps = crv_eval(s, um, Side::Left).unwrap();
            let pc = crv_eval(&c, um, Side::Left).unwrap();
            assert!((ps - pc).length() < 1e-12);
        }
    }

    #[test]
    fn split_and_trim_reproduce_curve() {
        let c = cubic();
        let (l, r) = crv_split(&c, 0.45).unwrap();
        let t = crv_trim(&c, 0.2, 0.8).unwrap();
        for &(cv, u) in &[(&l, 0.1), (&r, 0.7), (&t, 0.5)] {
            let a = crv_eval(cv, u, Side::Left).unwrap();
            let b = crv_eval(&c, u, Side::Left).unwrap();
            assert!((a - b).length() < 1e-12);
        }
        assert!(matches!(
            crv_split(&c, 0.0),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Parameter))
        ));
        assert!(matches!(
            crv_trim(&c, 0.5, 0.5),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    /// WR-361: a piece of a curve along an iso-line stays on it. `issue_2479`'s seam trim
    /// (u = 6 pi, v 0 to 22) cut at v = 1 got u an ulp past 6 pi from the rounded
    /// `alf*u + (1 - alf)*u`.
    #[test]
    fn split_and_trim_keep_a_shared_coordinate() {
        let u = 18.849_555_921_538_76;
        let pw = vec![
            CPoint::new(u, 0.0, NOZ, NOW),
            CPoint::new(u, 22.0, NOZ, NOW),
        ];
        let c = Curve::new(pw, 1, vec![0.0, 0.0, 22.0, 22.0]).unwrap();
        let t = crv_trim(&c, 1.0, 21.0).unwrap();
        let (l, r) = crv_split(&c, 1.0).unwrap();
        for p in t.cpts().iter().chain(l.cpts()).chain(r.cpts()) {
            assert_eq!(p.x, u);
        }
        assert_eq!(t.cpts()[0].y, 1.0);
        // a combination without a finite weight (a zero-length span) stays NaN, shared
        // coordinates included: the shared-coordinate rule never hides a failed insertion
        let a = CPoint::new(u, 0.0, NOZ, NOW);
        let nan = CPoint::affine2(f64::NAN, a, a);
        assert!(nan.x.is_nan() && nan.y.is_nan(), "{nan:?}");
    }

    /// #17896: [`crv_point_by_insertion`] is the end of [`crv_split`]'s left piece and the
    /// start of its right piece (one triangle); at the domain end the last control point,
    /// at a knot of multiplicity the degree the control point already there; outside the
    /// domain an error.
    #[test]
    fn point_by_insertion_is_the_split_point() {
        let c = cubic();
        for u in [0.05, 0.3, 0.31, 0.45, 0.6, 0.99] {
            let (l, r) = crv_split(&c, u).unwrap();
            let at = crv_point_by_insertion(&c, u).unwrap();
            assert_eq!(at, *l.cpts().last().unwrap(), "u = {u}");
            assert_eq!(at, r.cpts()[0], "u = {u}");
        }
        assert_eq!(crv_point_by_insertion(&c, 1.0).unwrap(), c.cpts()[5]);
        assert_eq!(crv_point_by_insertion(&c, 0.0).unwrap(), c.cpts()[0]);
        let u = vec![0.0, 0.0, 0.0, 0.25, 0.5, 0.5, 1.0, 1.0, 1.0];
        let full = Curve::new(c.cpts().to_vec(), 2, u).unwrap();
        let (l, _) = crv_split(&full, 0.5).unwrap();
        let at = crv_point_by_insertion(&full, 0.5).unwrap();
        assert_eq!(at, *l.cpts().last().unwrap());
        assert!(c.cpts().contains(&at), "{at:?}");
        assert!(crv_point_by_insertion(&c, 1.5).is_err());
        assert!(crv_point_by_insertion(&c, -0.5).is_err());
    }

    #[test]
    fn remove_inserted_knot() {
        // A Bezier line with an extra knot: the knot is removable.
        let mut c = line(2);
        let (l, r) = crv_split(&c, 0.5).unwrap();
        let mut pw = l.cpts().to_vec();
        pw.extend_from_slice(&r.cpts()[1..]);
        let u = vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
        c = Curve::new(pw, 2, u).unwrap();
        let flag = crv_remove_knots(&mut c, 1e-6).unwrap();
        assert!(!flag);
        assert_eq!(c.m(), 5);
        assert_eq!(c.n(), 2);
    }

    /// The heap-allocating `basis_eval` / `crv_eval` as they were before
    /// `basis_eval_into` (the reference for the bit-identity test).
    fn old_basis_eval(knt: &KnotVector<'_>, p: usize, u: f64, side: Side) -> Result<Basis> {
        const OP: &str = OP_BEVAL;
        check_degree(p, OP)?;
        let knot_tol = EFF_ZERO_SQ;
        let uk = knt.knots();
        let pi = sx(p, OP)?;
        let m = sx(knt.last_index(), OP)?;
        let mut n = vec![0.0_f64; p + 1];
        if u == get(uk, pi, OP)? || u == get(uk, m - pi, OP)? {
            return Err(at_domain_end(OP));
        }
        let span = knt.find_span(p, u, side)?;
        let i = sx(span, OP)?;
        let mut left = [0.0_f64; MAX_DEGREE];
        let mut right = [0.0_f64; MAX_DEGREE];
        set(&mut n, 0, 1.0, OP)?;
        for k in 1..=pi {
            set(&mut left, k, u - get(uk, i + 1 - k, OP)?, OP)?;
            set(&mut right, k, get(uk, i + k, OP)? - u, OP)?;
            let mut saved = 0.0;
            for l in 0..k {
                let rr = get(&right, l + 1, OP)?;
                let ll = get(&left, k - l, OP)?;
                let delta = rr + ll;
                if delta < knot_tol {
                    return Err(degenerate(OP));
                }
                let temp = get(&n, l, OP)?;
                set(&mut n, l, saved + temp * (rr / delta), OP)?;
                saved = temp * (ll / delta);
            }
            set(&mut n, k, saved, OP)?;
        }
        Ok(Basis { span, values: n })
    }

    fn old_crv_eval(cur: &Curve, u: f64, side: Side) -> Result<Vec3> {
        let pw = cur.cpts();
        let p = cur.degree();
        let knt = cur.knot_vector()?;
        let basis = old_basis_eval(&knt, p, u, side)?;
        let mut cw = CPoint::new(0.0, 0.0, 0.0, 0.0);
        let spn_p = basis.span - p;
        for (i, &alpha) in basis.values.iter().enumerate().take(p + 1) {
            let aw = pw[spn_p + i];
            if alpha == 1.0 {
                cw.x += aw.x;
                cw.y += aw.y;
                if aw.z != NOZ {
                    cw.z += aw.z;
                } else {
                    cw.z = NOZ;
                }
                if aw.w != NOW {
                    cw.w += aw.w;
                } else {
                    cw.w = NOW;
                }
            } else if alpha != 0.0 {
                cw.x += alpha * aw.x;
                cw.y += alpha * aw.y;
                if aw.z != NOZ {
                    cw.z += alpha * aw.z;
                } else {
                    cw.z = NOZ;
                }
                if aw.w != NOW {
                    cw.w += alpha * aw.w;
                } else {
                    cw.w = NOW;
                }
            }
        }
        Ok(to_euclid(cw))
    }

    #[test]
    fn stack_basis_eval_is_bit_identical_to_the_heap_path() {
        // a fixed-seed LCG: deterministic control points, weights and knots
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut rnd = move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut compared = 0;
        for p in 1..=7usize {
            for rational in [false, true] {
                let n_cpts = p + 1 + 4;
                let pw: Vec<CPoint> = (0..n_cpts)
                    .map(|_| {
                        let w = if rational { 0.25 + 2.0 * rnd() } else { NOW };
                        let (x, y, z) = (rnd() * 10.0 - 5.0, rnd() * 10.0 - 5.0, rnd() * 3.0);
                        if rational {
                            CPoint::new(x * w, y * w, z * w, w)
                        } else {
                            CPoint::new(x, y, z, w)
                        }
                    })
                    .collect();
                // clamped knots with non-uniform interior knots (a double knot from
                // degree 2 on)
                let mut u = vec![0.0; p + 1];
                let mut t = 0.0;
                for k in 0..n_cpts - p - 1 {
                    if k != 2 || p < 2 {
                        t += 0.1 + rnd();
                    }
                    u.push(t);
                }
                let end = t + 0.1 + rnd();
                u.extend(vec![end; p + 1]);
                let c = Curve::new(pw, p, u.clone()).unwrap();
                let knt = c.knot_vector().unwrap();
                let mut params: Vec<f64> = (1..64).map(|j| end * f64::from(j) / 64.0).collect();
                params.extend(u.iter().copied()); // knots themselves, domain ends included
                for &x in &params {
                    for side in [Side::Left, Side::Right] {
                        let old = old_basis_eval(&knt, p, x, side);
                        let new = basis_eval(&knt, p, x, side);
                        match (&old, &new) {
                            (Ok(a), Ok(b)) => {
                                assert_eq!(a.span, b.span);
                                let ab: Vec<u64> = a.values.iter().map(|v| v.to_bits()).collect();
                                let bb: Vec<u64> = b.values.iter().map(|v| v.to_bits()).collect();
                                assert_eq!(ab, bb, "p {p} u {x}");
                            }
                            (Err(a), Err(b)) => assert_eq!(format!("{a:?}"), format!("{b:?}")),
                            _ => panic!("p {p} u {x}: {old:?} vs {new:?}"),
                        }
                        let old = old_crv_eval(&c, x, side);
                        let new = crv_eval(&c, x, side);
                        match (&old, &new) {
                            (Ok(a), Ok(b)) => {
                                assert_eq!(
                                    [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
                                    [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()],
                                    "p {p} rational {rational} u {x}"
                                );
                                compared += 1;
                            }
                            (Err(a), Err(b)) => assert_eq!(format!("{a:?}"), format!("{b:?}")),
                            _ => panic!("p {p} u {x}: {old:?} vs {new:?}"),
                        }
                    }
                }
            }
        }
        assert!(compared > 1000, "{compared}");
    }

    #[test]
    fn basis_partition_of_unity() {
        let c = cubic();
        let knt = c.knot_vector().unwrap();
        for &u in &[0.05, 0.3, 0.55, 0.99] {
            let b = basis_eval(&knt, 3, u, Side::Left).unwrap();
            let s: f64 = b.values.iter().sum();
            assert!((s - 1.0).abs() < 1e-14);
            let d = basis_derivs(&knt, 3, u, Side::Left, 2).unwrap();
            assert_eq!(d.span, b.span);
            let mut t = 0.0;
            for i in 0..6 {
                t += basis_i_eval(&knt, i, 3, u, Side::Left).unwrap();
            }
            assert!((t - 1.0).abs() < 1e-14);
        }
        let (mx, u) = basis_find_global_max(&knt, 2, 3, 1e-10).unwrap();
        assert!(mx > 0.0 && mx <= 1.0 && u > 0.0 && u < 1.0);
        let sm = basis_find_all_span_maxima(&knt, 2, 3, 1e-10).unwrap();
        assert_eq!(sm.max.len(), 4);
        assert!(basis_i_eval(&knt, 6, 3, 0.5, Side::Left).is_err());
    }

    #[test]
    fn degenerate_curves() {
        let c = cubic();
        assert!(!is_ncrv_degenerate(&c, EFF_ZERO).unwrap());
        let pw = vec![CPoint::new(1.0, 1.0, 1.0, NOW); 2];
        let d = Curve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        assert!(is_ncrv_degenerate(&d, EFF_ZERO).unwrap());
    }

    #[test]
    fn absurd_derivative_orders_are_errors() {
        // fuzz regressions (nurbs.nurbs_crv fuzz00220, fuzz00094, fuzz00112): the
        // derivative rows were allocated with an aborting `vec!`
        let c = line(3);
        let knt = c.knot_vector().unwrap();
        // (sizes beyond the 47-bit address space, so no test machine can grant them)
        for der in [1usize << 44, 1 << 62, usize::MAX] {
            assert!(basis_derivs(&knt, 3, 0.5, Side::Left, der).is_err());
            assert!(crv_rational_basis_derivs(&c, 0.5, Side::Left, der).is_err());
            assert!(basis_i_derivs(&knt, 1, 3, 0.5, Side::Left, der).is_err());
        }
        assert!(allocate_nurb_curve(1 << 47, 3, 3).is_err());
        assert!(allocate_nurb_curve(3, 3, 1 << 48).is_err());
        assert!(allocate_nurb_curve(3, 3, 7).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
