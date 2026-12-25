
    use super::*;
    use crate::math::det;
    use crate::nurbs::knots::Side;
    use crate::nurbs::math::NOW;

    fn sample() -> Surface {
        let net: Vec<Vec<CPoint>> = (0..5)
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

    /// SCX catalogue 134: two pieces of one surface that meet along a joint, each with a
    /// knot across inserted that the other lacks (the first at u 0.5, the second at u 0.2).
    /// Knot insertion does not move a surface, so the pieces still meet exactly and their
    /// join is the surface they were cut from. Before, the join took the first piece's
    /// knots across for both (same counts, other values), and the second half came out
    /// moved. Joined in u (the transposed pieces) the same holds.
    #[test]
    fn a_join_keeps_both_pieces_when_their_knots_across_differ() {
        let s = sample();
        for dir in [Direction::V, Direction::U] {
            let (across, t) = if dir == Direction::V {
                (Direction::U, 0.3)
            } else {
                (Direction::V, 0.4)
            };
            let (a, b) = super::super::p1::split(&s, t, dir).unwrap();
            let a = insert_knots(&a, &[0.5], across).unwrap();
            let b = insert_knots(&b, &[0.2], across).unwrap();
            let joined = join(&a, &b, dir, 1e-9).unwrap();
            let d = max_dist(&s, &joined);
            assert!(
                d < 1e-9,
                "{dir:?}: the joined surface is {d} off the surface cut"
            );
        }
    }

    /// `BSplineSurface::join_surface` (the fillet's piece joins and the seam heal's
    /// re-seam) makes its two pieces compatible across before it calls `join`. After that
    /// their knots across are equal bit for bit, also where two knots lay within the
    /// knot-merge tolerance of each other, so `join` takes its old path for them and
    /// their results do not move.
    #[test]
    fn pieces_made_compatible_across_have_equal_knots_there() {
        let s = sample();
        let (a, b) = super::super::p1::split(&s, 0.3, Direction::V).unwrap();
        let a = insert_knots(&a, &[0.5, 0.7], Direction::U).unwrap();
        let b = insert_knots(&b, &[0.2, 0.7 + 1e-12], Direction::U).unwrap();
        let mut pair = [a, b];
        make_compatible(&mut pair, Direction::U).unwrap();
        assert_eq!(pair[0].u_knots(), pair[1].u_knots());
        assert_eq!(pair[0].p(), pair[1].p());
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
    fn remove_all_undoes_insertion() {
        let s = sample();
        let a = insert_knots(&s, &[0.2, 0.7, 0.7], Direction::U).unwrap();
        let a = insert_knots(&a, &[0.25, 0.8], Direction::V).unwrap();
        let rm = remove_all_knots(&a, 1e-9, Direction::UV).unwrap();
        assert_eq!(rm.n(), s.n());
        assert_eq!(rm.m(), s.m());
        assert_eq!(rm.u_knots(), s.u_knots());
        assert_eq!(rm.v_knots(), s.v_knots());
        assert!(max_dist(&s, &rm) < 1e-9);

        let ru = remove_all_knots(&a, 1e-9, Direction::U).unwrap();
        assert_eq!(ru.n(), s.n());
        assert_eq!(ru.m(), a.m());
        let rv = remove_all_knots(&a, 1e-9, Direction::V).unwrap();
        assert_eq!(rv.n(), a.n());
        assert_eq!(rv.m(), s.m());
        // Nothing removable at a zero tolerance on the original.
        assert_eq!(remove_all_knots(&s, 0.0, Direction::UV).unwrap(), s);
    }

    #[test]
    fn split_then_join_round_trips() {
        let s = sample();
        let (a, b) = super::super::p1::split(&s, 0.4, Direction::U).unwrap();
        let j = join(&a, &b, Direction::U, 1e-9).unwrap();
        assert_eq!(j.n(), s.n());
        assert!(max_dist(&s, &j) < 1e-9);
        let (a, b) = super::super::p1::split(&s, 0.3, Direction::V).unwrap();
        let j = join(&a, &b, Direction::V, 1e-9).unwrap();
        assert!(max_dist(&s, &j) < 1e-9);
        assert!(matches!(
            join(&s, &a, Direction::U, 1e-9),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn rational_and_non_rational_halves_join_as_rational() {
        let s = sample();
        for (t, dir, rational_first) in [(0.4, Direction::U, true), (0.3, Direction::V, false)] {
            let (mut a, mut b) = super::super::p1::split(&s, t, dir).unwrap();
            if rational_first {
                a.non_rat_to_rat();
            } else {
                b.non_rat_to_rat();
            }
            let j = join(&a, &b, dir, 1e-9).unwrap();
            // The joint knot is removed again and every weight is the 1.0 of `s`.
            assert_eq!((j.n(), j.m()), (s.n(), s.m()));
            assert!(j.rows().flatten().all(|pw| pw.w == 1.0));
            assert!(max_dist(&s, &j) < 1e-9);
        }
        // A rational piece keeps its own weights. With `tol < 0` no knot goes, so the
        // joined net is `a`'s points, the averaged joint column, then `b`'s with weight 1.0.
        let (mut a, b) = super::super::p1::split(&s, 0.3, Direction::V).unwrap();
        for i in 0..=a.n() {
            let w = 2.0 + 0.25 * f64::from(u32::try_from(i).unwrap());
            for k in 0..=a.m() {
                let c = a.cpt_mut(i, k).unwrap();
                *c = CPoint::new(c.x * w, c.y * w, c.z * w, w);
            }
        }
        let mut b1 = b.clone();
        b1.non_rat_to_rat();
        let j = join(&a, &b, Direction::V, -1.0).unwrap();
        let m1 = a.m();
        assert_eq!((j.n(), j.m()), (a.n(), m1 + b.m()));
        for i in 0..=a.n() {
            for k in 0..m1 {
                assert_eq!(j.cpt(i, k).unwrap(), a.cpt(i, k).unwrap());
            }
            let joint = CPoint::combine2(0.5, a.cpt(i, m1).unwrap(), 0.5, b1.cpt(i, 0).unwrap());
            assert_eq!(j.cpt(i, m1).unwrap(), joint);
            for k in 1..=b.m() {
                assert_eq!(j.cpt(i, m1 + k).unwrap(), b1.cpt(i, k).unwrap());
            }
        }
    }

    #[test]
    fn piece_mixed_through_cpt_mut_is_refused() {
        // `Surface::new` refuses a mixed net, but `cpt_mut` can mix one later. Their
        // rational conversion judges a piece by `Pw[0][0]` alone: it would give the
        // weighted points of a "non-rational" piece the weight 1.0 (moving them), and
        // keep `NOW` as a weight on a "rational" one. So `join` and `make_compatible`
        // refuse such a piece themselves (not only through the `Surface::new` of the
        // joined net), and `make_compatible` changes nothing.
        fn refused_by<T>(r: &Result<T>, op: &str) -> bool {
            const WHY: &str = "control points mix rational and non-rational";
            matches!(r, Err(SolidError::InvalidInput { operation, reason }) if *operation == op && *reason == WHY)
        }
        let mut not_refused = Vec::new();
        let s = sample();
        for (t, dir) in [(0.4, Direction::U), (0.3, Direction::V)] {
            let (a, b) = super::super::p1::split(&s, t, dir).unwrap();
            let mut rational = a.clone();
            rational.non_rat_to_rat();
            // An inner point, and the last one (on the joint row when the piece is first).
            for last in [false, true] {
                let at = |x: &Surface| if last { (x.n(), x.m()) } else { (1, 1) };
                // A weighted point among non-rational ones, and the reverse.
                let mut weighted = b.clone();
                let (i, k) = at(&weighted);
                let c = weighted.cpt_mut(i, k).unwrap();
                *c = CPoint::new(c.x * 2.0, c.y * 2.0, c.z * 2.0, 2.0);
                let mut unweighted = rational.clone();
                let (i, k) = at(&unweighted);
                let c = unweighted.cpt_mut(i, k).unwrap();
                *c = c.unweighted();
                let pairs = [
                    (&rational, &weighted),
                    (&weighted, &rational),
                    (&a, &weighted),
                    (&unweighted, &a),
                    (&a, &unweighted),
                ];
                for (n, (p1, p2)) in pairs.into_iter().enumerate() {
                    let r = join(p1, p2, dir, 1e-9);
                    if !refused_by(&r, "nurbs::srf_tool::p3::join") {
                        not_refused
                            .push(format!("join {dir:?} last={last} pair {n}: {:?}", r.err()));
                    }
                    let mut pair = [p1.clone(), p2.clone()];
                    let r = make_compatible(&mut pair, dir);
                    if !refused_by(&r, "nurbs::srf_tool::p3::make_compatible")
                        || pair != [p1.clone(), p2.clone()]
                    {
                        not_refused.push(format!(
                            "make_compatible {dir:?} last={last} pair {n}: {:?}",
                            r.err()
                        ));
                    }
                }
            }
        }
        assert!(not_refused.is_empty(), "{not_refused:#?}");
    }

    #[test]
    fn compatible_surfaces_share_knots() {
        let s = sample();
        let mut t = elevate_degree(&s, 1, Direction::V).unwrap();
        t = insert_knots(&t, &[0.6], Direction::U).unwrap();
        let mut v = vec![s.clone(), t];
        make_compatible(&mut v, Direction::UV).unwrap();
        assert_eq!(v[0].u_knots(), v[1].u_knots());
        assert_eq!(v[0].v_knots(), v[1].v_knots());
        assert_eq!(v[0].degrees(), v[1].degrees());
        assert!(max_dist(&s, &v[0]) < 1e-9);
        assert!(make_compatible(&mut [], Direction::U).is_err());
    }

    #[test]
    fn absurd_degree_is_an_error() {
        let s = sample();
        let (u, v) = (s.u_knots().to_vec(), s.v_knots().to_vec());
        let bad = Surface::new(s.cpts(), i64::MAX as usize, s.q(), u, v).unwrap();
        assert!(remove_all_knots(&bad, 0.1, Direction::UV).is_err());
    }

    #[test]
    fn stuck_removal_loop_is_not_converged() {
        // fuzz (nlib.srf_tool_p3 fuzz00246): a control point at 1e300 makes the u
        // error bounds NaN; with nothing removable in v every `NL_UVDIR` step goes to
        // v and changes nothing, so upstream loops forever.
        use crate::nurbs::math::CPoint;
        let net = vec![
            vec![
                CPoint::new(
                    1626.3087426842285,
                    -9.743918576531186,
                    5.643171203164258,
                    1.0,
                ),
                CPoint::new(
                    519.5078505845089,
                    -2.9675111313088722,
                    1.7078684560266675,
                    0.36724555114660634,
                ),
                CPoint::new(
                    0.16358720963267612,
                    0.21218302875865636,
                    -0.1386939392132162,
                    0.07033813493236826,
                ),
                CPoint::new(
                    -2.9596848534411486,
                    6.906520213597406,
                    3.9556725479410804,
                    0.8874920132658637,
                ),
                CPoint::new(
                    -6.458485261542945,
                    5.280748590770612,
                    0.1518901176891312,
                    1.0,
                ),
            ],
            vec![
                CPoint::new(
                    -1.5787813219128228,
                    0.7418135932976195,
                    -9.03132939503351,
                    1.0,
                ),
                CPoint::new(
                    -6.229192732531399,
                    1016.7293044374496,
                    -2.884348915780943,
                    1.0,
                ),
                CPoint::new(
                    -8.411305618125482,
                    1493.461188913565,
                    -8.168913180903867e-07,
                    1.0,
                ),
                CPoint::new(
                    -1.422549489599622e-06,
                    -2.1715420326530586,
                    -14.026370188646485,
                    1.5699444326596041,
                ),
                CPoint::new(
                    9.361202292046882e-07,
                    9.882733024988777,
                    -3.6075633563374776,
                    1.0,
                ),
            ],
            vec![
                CPoint::new(
                    2.9196125327924736,
                    -4.289018443510048,
                    8.210002077396046,
                    0.9431015856528775,
                ),
                CPoint::new(
                    -1.256655965527212,
                    -4.6044238256936065,
                    0.005063449909195938,
                    0.9818282734558954,
                ),
                CPoint::new(
                    -3.216286737780081,
                    -4.752421516194052,
                    -3.8449405010672955,
                    1.0,
                ),
                CPoint::new(
                    -1.4301272519182891e-06,
                    11.539207454443742,
                    -4.472860455363832,
                    1.4889698651863237,
                ),
                CPoint::new(
                    3.678236824741495,
                    2.9872992417753297,
                    5.681212789521694,
                    0.7351019376987773,
                ),
            ],
            vec![
                CPoint::new(
                    0.0,
                    -5.47642869895013,
                    -15.524988749452309,
                    1.6831404287925364,
                ),
                CPoint::new(
                    -1.9002930294812972,
                    -1.7490147291009897,
                    -4.958237472739259,
                    1.632269172959596,
                ),
                CPoint::new(-2.791967666389214, 0.0, 0.0, 1.6083988498724937),
                CPoint::new(-2.62985801022589, 2.306046547439225, 6.327673951208524, 1.0),
                CPoint::new(
                    5399.490649237752,
                    4.311559664997214,
                    2.3594855955162117,
                    1.0,
                ),
            ],
            vec![
                CPoint::new(
                    0.09516099892339171,
                    0.0,
                    -0.010259986886403916,
                    0.01968707308526039,
                ),
                CPoint::new(
                    0.030391701947088776,
                    -3.188545969307479,
                    -1293.9973169913883,
                    0.44467229738037856,
                ),
                CPoint::new(
                    0.0,
                    -4.684707627187429,
                    -1901.1749581854826,
                    0.6440881451920273,
                ),
                CPoint::new(
                    1e+300,
                    1.921649850073933,
                    -13.850288600357576,
                    1.9056967771560864,
                ),
                CPoint::new(
                    0.0,
                    0.649768547588242,
                    12.305716587561323,
                    1.5177859821925366,
                ),
            ],
        ];
        let s = Surface::new(
            net,
            1,
            1,
            vec![
                -0.42006782694164,
                -0.42006782694164,
                0.377647184343457,
                1.175362195628554,
                1.973077206913651,
                2.770792218198748,
                2.770792218198748,
            ],
            vec![
                67.2383433427168,
                67.2383433427168,
                121.29078320883525,
                146.65381351199017,
                161.5377674219393,
                172.7821035234011,
                172.7821035234011,
            ],
        )
        .unwrap();
        assert!(matches!(
            remove_all_knots(&s, 0.0, Direction::UV),
            Err(SolidError::NotConverged { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
