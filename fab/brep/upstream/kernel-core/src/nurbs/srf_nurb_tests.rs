
    use super::*;

    fn bilinear() -> Surface {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(1.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 1.0, 1.0, NOW),
            ],
        ];
        Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap()
    }

    fn flat() -> Surface {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(2.0, 0.0, 0.0, NOW),
                CPoint::new(2.0, 1.0, 0.0, NOW),
            ],
        ];
        Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap()
    }

    #[test]
    fn eval_and_derivs_bilinear() {
        let s = bilinear();
        let p = s.eval(0.5, 0.5, Side::Left, Side::Left).unwrap();
        assert_eq!(p, Vec3::new(0.5, 0.5, 0.25));
        let sd = s
            .derivs(0.5, 0.5, Side::Left, Side::Left, false, 1, 1)
            .unwrap();
        assert_eq!(sd[0][0], p);
        assert_eq!(sd[1][0], Vec3::new(1.0, 0.0, 0.5));
        assert_eq!(sd[0][1], Vec3::new(0.0, 1.0, 0.5));
        assert_eq!(sd[1][1], Vec3::new(0.0, 0.0, 1.0));
        let bd = s
            .basis_derivs(0.5, 0.5, Side::Left, Side::Left, false, 1, 1)
            .unwrap();
        assert_eq!(bd.get(0, 0, 0, 0), Some(0.25));
        assert_eq!(bd.get(2, 0, 0, 0), None);
        assert!(s
            .basis_derivs(0.5, 0.5, Side::Left, Side::Left, false, 5, 1)
            .is_err());
    }

    /// A clamped surface of degrees `(p, q)` over `(n+1) x (m+1)` points with one
    /// interior knot run in each direction; weights `1 + 0.1 * ..` when `rational`.
    fn spline(p: usize, q: usize, n: usize, m: usize, rational: bool) -> Surface {
        let knots = |deg: usize, last: usize| -> Vec<f64> {
            let inner = last - deg;
            let mut k = vec![0.0; deg + 1];
            k.extend((1..=inner).map(|i| i as f64 / (inner + 1) as f64));
            k.extend(vec![1.0; deg + 1]);
            k
        };
        let net = (0..=n)
            .map(|i| {
                (0..=m)
                    .map(|j| {
                        let (x, y) = (i as f64, j as f64);
                        let z = det::sin(x * 0.7 + y * 1.3);
                        let w = if rational {
                            1.0 + 0.1 * ((i + 2 * j) % 3) as f64
                        } else {
                            NOW
                        };
                        let f = if rational { w } else { 1.0 };
                        CPoint::new(x * f, y * f, z * f, w)
                    })
                    .collect()
            })
            .collect();
        Surface::new(net, p, q, knots(p, n), knots(q, m)).unwrap()
    }

    /// Scratch width four holds cubic basis functions; it does not request
    /// fourth derivatives. Count the actual rational recurrence outputs.
    #[test]
    fn rational_basis_requested_order_counts() {
        let s = spline(3, 3, 5, 5, true);
        let (_, _, su, sv) = s.array_sizes();
        for order in 0..=2 {
            let mut du: Derivatives<4> = [[0.0; 4]; MAX_DERIVATIVE + 1];
            let mut dv: Derivatives<4> = [[0.0; 4]; MAX_DERIVATIVE + 1];
            let ku = univariate_derivs::<4>(
                s.u_knots(),
                su,
                3,
                0.37,
                Side::Left,
                order as isize,
                &mut du,
                "test",
            )
            .unwrap();
            let kv = univariate_derivs::<4>(
                s.v_knots(),
                sv,
                3,
                0.61,
                Side::Left,
                order as isize,
                &mut dv,
                "test",
            )
            .unwrap();
            let mut counts = [[0; 3]; 3];
            s.rational_basis_derivs::<4>(ku, kv, &du, &dv, true, order, order, |k, l, _, _, _| {
                counts[k][l] += 1;
                Ok(())
            })
            .unwrap();
            for (k, row) in counts.iter().enumerate() {
                for (l, &count) in row.iter().enumerate() {
                    // Four nonzero basis functions in each parameter direction.
                    assert_eq!(count, if k + l <= order { 16 } else { 0 });
                }
            }
            let count: usize = counts.iter().flatten().sum();
            assert_eq!(count, 16 * (order + 1) * (order + 2) / 2);
            eprintln!("requested order={order}, rational recurrence outputs={count}");
        }
    }

    #[test]
    fn ssi_derivative_order_bitwise_equality() {
        // The normalization solver consumes only these three entries. Its
        // proposed order reduction requires exact bits, including signed zero.
        for rational in [false, true] {
            for (p, q, n, m) in [(3, 2, 5, 5), (1, 1, 3, 3), (5, 2, 7, 4)] {
                let s = spline(p, q, n, m, rational);
                for u in [0.0, 0.25, 0.37, 0.5, 0.75, 1.0] {
                    for v in [0.0, 0.25, 0.61, 0.75, 1.0] {
                        for side in [Side::Left, Side::Right] {
                            let first = s.derivs(u, v, side, side, true, 1, 1).unwrap();
                            let second = s.derivs(u, v, side, side, true, 2, 2).unwrap();
                            for (i, j) in [(0, 0), (1, 0), (0, 1)] {
                                let a = first[i][j];
                                let b = second[i][j];
                                assert_eq!(
                                    [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
                                    [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()],
                                    "rational={rational}, degree=({p},{q}), uv=({u},{v}), side={side:?}, entry=({i},{j})"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn first_derivs_into_matches_derivs_bit_for_bit() {
        let surfaces = [
            spline(3, 1, 6, 4, false),
            spline(1, 1, 3, 3, false),
            spline(3, 2, 5, 5, true),
            spline(8, 1, 9, 2, false),
            spline(5, 2, 7, 4, true),
            spline(4, 3, 6, 5, false),
            // each direction's tables sized on its own: 8 x 4, 4 x 17, 17 x 8
            spline(7, 1, 9, 2, true),
            spline(1, 9, 2, 11, false),
            spline(9, 5, 10, 6, true),
            bilinear(),
        ];
        let params = [-0.2, 0.0, 0.25, 1.0 / 3.0, 0.5, 0.75, 1.0, 1.3];
        let sides = [Side::Left, Side::Right];
        for s in &surfaces {
            for &u in &params {
                for &v in &params {
                    for &ufl in &sides {
                        for &vfl in &sides {
                            for upper in [false, true] {
                                // against the general (BasisDerivs) path, which `derivs`
                                // no longer takes for first derivatives
                                let full = s.derivs_general(u, v, ufl, vfl, upper, 1, 1);
                                let mut block = [[Vec3::new(9.0, 9.0, 9.0); 2]; 2];
                                let r = s.first_derivs_into(u, v, ufl, vfl, upper, &mut block);
                                let net = s.euclid_net().unwrap();
                                let mut by_net = [[Vec3::new(7.0, 7.0, 7.0); 2]; 2];
                                let rn = s.first_derivs_net_into(
                                    Some(&net),
                                    u,
                                    v,
                                    ufl,
                                    vfl,
                                    upper,
                                    &mut by_net,
                                );
                                assert_eq!(r.is_ok(), rn.is_ok());
                                if r.is_ok() {
                                    for (a, b) in
                                        block.iter().flatten().zip(by_net.iter().flatten())
                                    {
                                        assert_eq!(
                                            [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
                                            [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()]
                                        );
                                    }
                                }
                                match full {
                                    Ok(full) => {
                                        assert!(r.is_ok());
                                        for k in 0..2 {
                                            for l in 0..2 {
                                                let (a, b) = (full[k][l], block[k][l]);
                                                assert_eq!(
                                                    [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
                                                    [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()],
                                                );
                                            }
                                        }
                                    }
                                    Err(e) => assert_eq!(r.err(), Some(e)),
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn second_derivs_into_matches_derivs_bit_for_bit() {
        let surfaces = [
            spline(3, 1, 6, 4, false),
            spline(1, 1, 3, 3, false),
            spline(3, 2, 5, 5, true),
            spline(3, 3, 6, 6, false),
            spline(3, 3, 6, 6, true),
            spline(8, 1, 9, 2, false),
            spline(5, 2, 7, 4, true),
            spline(4, 3, 6, 5, false),
            spline(7, 1, 9, 2, true),
            spline(1, 9, 2, 11, false),
            spline(9, 5, 10, 6, true),
            bilinear(),
        ];
        let params = [-0.2, 0.0, 0.25, 1.0 / 3.0, 0.5, 0.75, 1.0, 1.3];
        let sides = [Side::Left, Side::Right];
        for s in &surfaces {
            let net = s.euclid_net().unwrap();
            for &u in &params {
                for &v in &params {
                    for &ufl in &sides {
                        for &vfl in &sides {
                            for upper in [false, true] {
                                let full = s.derivs_general(u, v, ufl, vfl, upper, 2, 2);
                                let mut block = [[Vec3::new(9.0, 9.0, 9.0); 3]; 3];
                                let r = s.second_derivs_into(u, v, ufl, vfl, upper, &mut block);
                                let mut by_net = [[Vec3::new(7.0, 7.0, 7.0); 3]; 3];
                                let rn = s.second_derivs_net_into(
                                    Some(&net),
                                    u,
                                    v,
                                    ufl,
                                    vfl,
                                    upper,
                                    &mut by_net,
                                );
                                assert_eq!(r.is_ok(), rn.is_ok());
                                if r.is_ok() {
                                    for (a, b) in
                                        block.iter().flatten().zip(by_net.iter().flatten())
                                    {
                                        assert_eq!(
                                            [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
                                            [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()]
                                        );
                                    }
                                }
                                match full {
                                    Ok(full) => {
                                        assert!(r.is_ok());
                                        for k in 0..3 {
                                            for l in 0..3 {
                                                let (a, b) = (full[k][l], block[k][l]);
                                                assert_eq!(
                                                    [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
                                                    [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()],
                                                    "mismatch at ({k},{l}) deg={:?} rat={} uv=({u},{v}) upper={upper}: full={a:?} fast={b:?}",
                                                    s.degrees(),
                                                    s.is_rational(),
                                                );
                                            }
                                        }
                                    }
                                    Err(e) => assert_eq!(r.err(), Some(e)),
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn normal_and_type_of_plane() {
        let s = flat();
        let r = s
            .eval_pt_deriv_normal_fast(0.3, 0.6, Side::Left, Side::Left)
            .unwrap();
        assert_eq!(r.n, Vec3::new(0.0, 0.0, 1.0));
        let t = s.surface_type(1e-6).unwrap();
        assert_eq!(t.kind, SurfaceKind::Plane);
        assert_eq!(t.cc, Vec3::new(2.0, 1.0, 0.0));
    }

    #[test]
    fn reverse_forms_agree() {
        let mut s = bilinear();
        let q = s.reversed(Direction::U).unwrap();
        s.reverse(Direction::U).unwrap();
        assert_eq!(s, q);
        assert!(s.reverse(Direction::UV).is_err());
        let b = s.bbox().unwrap();
        assert_eq!((b.xl, b.xr, b.zf), (0.0, 1.0, 1.0));
    }

    #[test]
    fn closed_smooth_and_cone() {
        let s = flat();
        assert_eq!(
            s.is_closed_smooth(1, &[1e-6, 1.0], Direction::UV).unwrap(),
            None
        );
        assert!(s.is_closed_smooth(2, &[1e-6, 1.0], Direction::UV).is_err());
        let c = EllipticCone {
            radius_front: 1.0,
            radius_rear: 2.0,
            height: 3.0,
            tilt_y_front: 10.0,
            tilt_y_rear: 0.0,
            tilt_x_front: 5.0,
            tilt_x_rear: -7.0,
        };
        let cone = cone_elliptic_ends(&c).unwrap();
        assert_eq!(cone.degrees(), (1, 2));
        let closed = cone.is_closed_smooth(0, &[1e-9], Direction::V).unwrap();
        assert_eq!(closed, Some(Direction::V));
    }

    #[test]
    fn closed_smooth_absurd_degree_is_an_error() {
        // fuzz (nlib.srf_nurb fuzz01067): p = q = i64::MAX overflowed `ii + 1`.
        let f = flat();
        let s = Surface::new(
            f.cpts(),
            i64::MAX as usize,
            i64::MAX as usize,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        assert!(s.is_closed_smooth(1, &[1e-6, 1.0], Direction::UV).is_err());
    }
    /// `nlib.srf_nurb` case `gen0652` (tols [0.001, 1.0]): rows `[wx, wy, wz, w]`.
    // The weights are the generator's 1/sqrt(2), as the case has them.
    #[allow(clippy::approx_constant)]
    const GEN0652: [[[f64; 4]; 5]; 9] = [
        [
            [
                -1.703002701750313,
                0.7735448152843192,
                1.4722476397469413,
                1.0,
            ],
            [
                -0.41389769497987433,
                0.7880282835525899,
                1.5942309418007503,
                0.7071067811865476,
            ],
            [
                0.2618622986480523,
                0.8260514062216804,
                1.169912816597166,
                1.0,
            ],
            [
                0.7842269092021439,
                0.3801848183434774,
                0.06027563022506944,
                0.7071067811865476,
            ],
            [
                -0.008598637103206852,
                0.19676705546035284,
                -0.6970927659576331,
                1.0,
            ],
        ],
        [
            [
                -1.204204758786658,
                0.5469787844392374,
                1.0410362896509515,
                0.7071067811865476,
            ],
            [
                -0.34392190291123537,
                1.223938038897442,
                0.9099951779012391,
                0.5000000000000001,
            ],
            [
                0.11268328259677719,
                1.5269880415085346,
                0.519949866494209,
                0.7071067811865476,
            ],
            [
                0.5032801294123179,
                0.9355491589854588,
                -0.1746750249510484,
                0.5000000000000001,
            ],
            [
                -0.0060801546046398165,
                0.13913531923012498,
                -0.4929190219247293,
                0.7071067811865476,
            ],
        ],
        [
            [
                -1.703002701750313,
                0.7735448152843192,
                1.4722476397469413,
                1.0,
            ],
            [
                -1.2766860833010154,
                1.4898602749997385,
                0.7337328701322507,
                0.7071067811865476,
            ],
            [
                -0.9583047415737298,
                1.8185917270335559,
                -0.04701522675232139,
                1.0,
            ],
            [
                -0.07856147911899733,
                1.082016809790626,
                -0.80022244144343,
                0.7071067811865476,
            ],
            [
                -0.008598637103206852,
                0.19676705546035284,
                -0.6970927659576331,
                1.0,
            ],
        ],
        [
            [
                -1.204204758786658,
                0.5469787844392374,
                1.0410362896509515,
                0.7071067811865476,
            ],
            [
                -1.4615848709860477,
                0.8830425680480978,
                0.127659798198727,
                0.5000000000000001,
            ],
            [
                -1.46793084501679,
                1.04488904328183,
                -0.5864394378053883,
                0.7071067811865476,
            ],
            [
                -0.6143828386624944,
                0.5946536881361144,
                -0.9570104046535606,
                0.5000000000000001,
            ],
            [
                -0.0060801546046398165,
                0.13913531923012498,
                -0.4929190219247293,
                0.7071067811865476,
            ],
        ],
        [
            [
                -1.703002701750313,
                0.7735448152843192,
                1.4722476397469413,
                1.0,
            ],
            [
                -1.9945118225934413,
                0.3059292853258852,
                0.4878416375011528,
                0.7071067811865476,
            ],
            [
                -1.9734636375015722,
                0.1442604645229919,
                -0.3947579428078579,
                1.0,
            ],
            [
                -0.7963872184114235,
                -0.10191417988322726,
                -1.046113674074528,
                0.7071067811865476,
            ],
            [
                -0.008598637103206852,
                0.19676705546035284,
                -0.6970927659576331,
                1.0,
            ],
        ],
        [
            [
                -1.204204758786658,
                0.5469787844392374,
                1.0410362896509515,
                0.7071067811865476,
            ],
            [
                -1.3590807988390778,
                -0.4503932236131225,
                0.5622524618457024,
                0.5000000000000001,
            ],
            [
                -1.322968195988075,
                -0.8408739378391721,
                0.02816740123201294,
                0.7071067811865476,
            ],
            [
                -0.5118787665155248,
                -0.7387821035251056,
                -0.522417741006585,
                0.5000000000000001,
            ],
            [
                -0.0060801546046398165,
                0.13913531923012498,
                -0.4929190219247293,
                0.7071067811865476,
            ],
        ],
        [
            [
                -1.703002701750313,
                0.7735448152843192,
                1.4722476397469413,
                1.0,
            ],
            [
                -1.1317234342723004,
                -0.39590270612126355,
                1.348339709169652,
                0.7071067811865476,
            ],
            [
                -0.7532965972797901,
                -0.8482798562888838,
                0.8221701005416294,
                1.0,
            ],
            [
                0.06640116990971762,
                -0.803746171330376,
                -0.18561560240602865,
                0.7071067811865476,
            ],
            [
                -0.008598637103206852,
                0.19676705546035284,
                -0.6970927659576331,
                1.0,
            ],
        ],
        [
            [
                -1.204204758786658,
                0.5469787844392374,
                1.0410362896509515,
                0.7071067811865476,
            ],
            [
                -0.2414178307642656,
                -0.1094977527637783,
                1.3445878415482146,
                0.5000000000000001,
            ],
            [
                0.2576459316254921,
                -0.3587749396124676,
                1.1345567055316106,
                0.7071067811865476,
            ],
            [
                0.6057842015592876,
                -0.39788663267576163,
                0.25991763869592716,
                0.5000000000000001,
            ],
            [
                -0.0060801546046398165,
                0.13913531923012498,
                -0.4929190219247293,
                0.7071067811865476,
            ],
        ],
        [
            [
                -1.703002701750313,
                0.7735448152843192,
                1.4722476397469413,
                1.0,
            ],
            [
                -0.41389769497987433,
                0.7880282835525899,
                1.5942309418007503,
                0.7071067811865476,
            ],
            [
                0.2618622986480523,
                0.8260514062216804,
                1.169912816597166,
                1.0,
            ],
            [
                0.7842269092021439,
                0.3801848183434774,
                0.06027563022506944,
                0.7071067811865476,
            ],
            [
                -0.008598637103206852,
                0.19676705546035284,
                -0.6970927659576331,
                1.0,
            ],
        ],
    ];
    /// `nlib.srf_nurb` case `gen1542` (tols [0.001, 0.5]): rows `[wx, wy, wz, w]`.
    // The weights are the generator's 1/sqrt(2), as the case has them.
    #[allow(clippy::approx_constant)]
    const GEN1542: [[[f64; 4]; 5]; 9] = [
        [
            [
                1.077244833001874,
                -1.5395190829686578,
                0.9352518981944178,
                1.0,
            ],
            [
                1.7337094283962637,
                -0.3885814088404935,
                1.4707584596208803,
                0.7071067811865476,
            ],
            [
                1.2858539145941201,
                1.1290816531093006,
                2.02837710590835,
                1.0,
            ],
            [
                0.08476261685327637,
                1.9853439956943004,
                1.397799953161796,
                0.7071067811865476,
            ],
            [
                -1.2547181115140909,
                1.8177184201864842,
                0.8320729888694953,
                1.0,
            ],
        ],
        [
            [
                0.7617271264137951,
                -1.088604383333233,
                0.6613229593308635,
                0.7071067811865476,
            ],
            [
                0.7434958877813607,
                -0.5838437568478878,
                1.8865797084223954,
                0.5000000000000001,
            ],
            [
                0.22698856229753112,
                0.3612829430262547,
                2.6315473569192878,
                0.7071067811865476,
            ],
            [
                -0.422485584476622,
                1.0947749947296834,
                1.834990253759934,
                0.5000000000000001,
            ],
            [
                -0.8872196851291925,
                1.2853210212015613,
                0.5883644528717789,
                0.7071067811865476,
            ],
        ],
        [
            [
                1.077244833001874,
                -1.5395190829686578,
                0.9352518981944178,
                1.0,
            ],
            [
                0.07947966608655625,
                -1.525702733733882,
                1.8585911098588126,
                0.7071067811865476,
            ],
            [
                -1.0535802505454896,
                -0.4790507466185918,
                2.576855299805935,
                1.0,
            ],
            [
                -1.569467145456431,
                0.8482226708009123,
                1.7856326033997283,
                0.7071067811865476,
            ],
            [
                -1.2547181115140909,
                1.8177184201864842,
                0.8320729888694953,
                1.0,
            ],
        ],
        [
            [
                0.7617271264137951,
                -1.088604383333233,
                0.6613229593308635,
                0.7071067811865476,
            ],
            [
                -0.6310946660688678,
                -1.5738257413482755,
                0.7418650460460011,
                0.5000000000000001,
            ],
            [
                -1.716976041667406,
                -1.0387630059592243,
                1.012676356339253,
                0.7071067811865476,
            ],
            [
                -1.7970761383268505,
                0.10479301022929591,
                0.6902755913835399,
                0.5000000000000001,
            ],
            [
                -0.8872196851291925,
                1.2853210212015613,
                0.5883644528717789,
                0.7071067811865476,
            ],
        ],
        [
            [
                1.077244833001874,
                -1.5395190829686578,
                0.9352518981944178,
                1.0,
            ],
            [
                -0.21025517556867354,
                -1.7886273578259726,
                -0.1481125409591538,
                0.7071067811865476,
            ],
            [
                -1.4633271931063367,
                -0.8508823158914741,
                -0.26105221884443697,
                1.0,
            ],
            [
                -1.8592019871116612,
                0.5852980467088217,
                -0.22107104741823824,
                0.7071067811865476,
            ],
            [
                -1.2547181115140909,
                1.8177184201864842,
                0.8320729888694953,
                1.0,
            ],
        ],
        [
            [
                0.7617271264137951,
                -1.088604383333233,
                0.6613229593308635,
                0.7071067811865476,
            ],
            [
                0.3337489452205133,
                -0.9556753261207703,
                -0.9513278102279767,
                0.5000000000000001,
            ],
            [
                -0.3524811210129288,
                -0.16456630515792675,
                -1.3818599447166455,
                0.7071067811865476,
            ],
            [
                -0.8322325270374694,
                0.722943425456801,
                -1.002917264890438,
                0.5000000000000001,
            ],
            [
                -0.8872196851291925,
                1.2853210212015613,
                0.5883644528717789,
                0.7071067811865476,
            ],
        ],
        [
            [
                1.077244833001874,
                -1.5395190829686578,
                0.9352518981944178,
                1.0,
            ],
            [
                1.4439745867410338,
                -0.6515060329325844,
                -0.5359451911970862,
                0.7071067811865476,
            ],
            [
                0.8761069720332727,
                0.7572500838364181,
                -0.8095304127420219,
                1.0,
            ],
            [
                -0.20497222480195365,
                1.7224193716022098,
                -0.6089036976561706,
                0.7071067811865476,
            ],
            [
                -1.2547181115140909,
                1.8177184201864842,
                0.8320729888694953,
                1.0,
            ],
        ],
        [
            [
                0.7617271264137951,
                -1.088604383333233,
                0.6613229593308635,
                0.7071067811865476,
            ],
            [
                1.7083394990707421,
                0.03430665837961711,
                0.19338685214841647,
                0.5000000000000001,
            ],
            [
                1.5914834829520086,
                1.2354796438275524,
                0.2370110558633886,
                0.7071067811865476,
            ],
            [
                0.5423580268127594,
                1.7129254099571884,
                0.14179739748595524,
                0.5000000000000001,
            ],
            [
                -0.8872196851291925,
                1.2853210212015613,
                0.5883644528717789,
                0.7071067811865476,
            ],
        ],
        [
            [
                1.077244833001874,
                -1.5395190829686578,
                0.9352518981944178,
                1.0,
            ],
            [
                1.7337094283962637,
                -0.3885814088404935,
                1.4707584596208803,
                0.7071067811865476,
            ],
            [
                1.2858539145941201,
                1.1290816531093006,
                2.02837710590835,
                1.0,
            ],
            [
                0.08476261685327637,
                1.9853439956943004,
                1.397799953161796,
                0.7071067811865476,
            ],
            [
                -1.2547181115140909,
                1.8177184201864842,
                0.8320729888694953,
                1.0,
            ],
        ],
    ];

    /// The gen0652 / gen1542 nets of `nlib.srf_nurb`: rational biquadratic spheres whose
    /// first and last u rows are the seam and whose v = 0 and v = 1 columns are poles.
    fn sphere(net: &[[[f64; 4]; 5]; 9]) -> Surface {
        let net = net
            .iter()
            .map(|row| {
                row.iter()
                    .map(|c| CPoint::new(c[0], c[1], c[2], c[3]))
                    .collect()
            })
            .collect();
        let u = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        let v = vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
        Surface::new(net, 2, 2, u, v).unwrap()
    }

    fn pole_fix() -> UpstreamFixes {
        UpstreamFixes {
            closed_smooth_pole_tangent_limit: true,
            ..UpstreamFixes::default()
        }
    }

    /// #2521 (WR-725): at the poles `S_u` is exactly zero on both sides of the seam,
    /// so upstream fails the angle with `NL_GEO_ERR`; by its limit `S_uv` the seam is
    /// smooth there as everywhere else.
    #[test]
    fn closed_smooth_pole_of_sphere_is_smooth() {
        for (net, tols) in [(&GEN0652, [0.001, 1.0]), (&GEN1542, [0.001, 0.5])] {
            let s = sphere(net);
            let d = s
                .derivs(0.0, 0.0, Side::Left, Side::Left, true, 1, 1)
                .unwrap();
            assert_eq!(d[1][0], Vec3::ZERO);
            let upstream = s.is_closed_smooth(1, &tols, Direction::U);
            assert!(matches!(
                upstream,
                Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Geometry))
            ));
            let fixed = s.is_closed_smooth_with_fixes(&pole_fix(), 1, &tols, Direction::U);
            assert_eq!(fixed.unwrap(), Some(Direction::U));
            let flag = s.is_closed_smooth_flag_with_fixes(&pole_fix(), 1, &tols, Direction::UV);
            assert_eq!(flag.unwrap(), (Some(Direction::U), None));
        }
    }

    /// #2521 (WR-725): the gen1542 sphere turned about an axis leaves `S_u` at the pole
    /// as rounding noise (1.8e-15, opposite on the two sides), so upstream measures 180
    /// degrees and reports the seam not smooth; by its limit it is smooth.
    #[test]
    fn closed_smooth_pole_noise_does_not_decide() {
        let mut s = sphere(&GEN1542);
        s.rotate_at_pt(
            Vec3::new(0.8023059287187584, -0.8849950821048629, 1.3585098475056792),
            Vec3::new(0.6152973741302618, 0.6277831403618859, 0.47675724437681416),
            -158.12925138258618,
        )
        .unwrap();
        let tols = [0.001, 0.5];
        let d1 = s
            .derivs(0.0, 0.0, Side::Left, Side::Left, true, 1, 1)
            .unwrap();
        let d2 = s
            .derivs(1.0, 0.0, Side::Right, Side::Left, true, 1, 1)
            .unwrap();
        let (a, b) = (d1[1][0], d2[1][0]);
        assert!(a != Vec3::ZERO && a.length() < 1e-14 && b.length() < 1e-14);
        assert!(vectors_angle(a, b).unwrap() > 90.0);
        assert_eq!(s.is_closed_smooth(1, &tols, Direction::U).unwrap(), None);
        let fixed = s.is_closed_smooth_with_fixes(&pole_fix(), 1, &tols, Direction::U);
        assert_eq!(fixed.unwrap(), Some(Direction::U));
    }

    

    #[test]
    fn derivs_upper_into_matches_derivs_general_bit_for_bit() {
        let make = |p: usize, q: usize, nu: usize, nv: usize, rational: bool| -> Surface {
            let clamped = |n: usize, d: usize| -> Vec<f64> {
                let mut k = vec![0.0; d + 1];
                let spans = n - d;
                for i in 1..spans {
                    k.push(i as f64 / spans as f64);
                }
                k.extend(core::iter::repeat_n(1.0, d + 1));
                k
            };
            let uk = clamped(nu, p);
            let vk = clamped(nv, q);
            let mut net = Vec::new();
            for i in 0..nu {
                let mut row = Vec::new();
                for j in 0..nv {
                    let w = if !rational {
                        NOW
                    } else if (i + j) % 2 == 0 {
                        1.0
                    } else {
                        std::f64::consts::FRAC_1_SQRT_2 + 0.1 * (i as f64)
                    };
                    let x = (i as f64) * 1.3 - 0.4 * (j as f64);
                    let y = (j as f64) * 0.9 + 0.25 * (i * j) as f64;
                    let z = 0.5 * det::sin((i as f64) - (j as f64));
                    row.push(if rational {
                        CPoint::new(x * w, y * w, z * w, w)
                    } else {
                        CPoint::new(x, y, z, NOW)
                    });
                }
                net.push(row);
            }
            Surface::new(net, p, q, uk, vk).unwrap()
        };

        for (p, q, nu, nv) in [
            (1, 1, 3, 3),
            (2, 1, 5, 2),
            (1, 2, 2, 5),
            (2, 2, 5, 5),
            (3, 2, 6, 4),
            (4, 3, 6, 5),
        ] {
            for rational in [false, true] {
                let s = make(p, q, nu, nv, rational);
                for (u, v) in [(0.0, 0.0), (0.25, 0.5), (0.5, 0.73), (1.0, 1.0)] {
                    for (ufl, vfl) in [(Side::Left, Side::Left), (Side::Right, Side::Right)] {
                        for order in 0..=3 {
                            let expected = s
                                .derivs_general(u, v, ufl, vfl, true, order, order)
                                .unwrap();
                            let mut got = [[Vec3::ZERO; 4]; 4];
                            s.derivs_upper_into(u, v, ufl, vfl, order, &mut got)
                                .unwrap();
                            for k in 0..=order {
                                for l in 0..=order {
                                    let a = expected[k][l];
                                    let b = got[k][l];
                                    assert_eq!(
                                        [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
                                        [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()],
                                        "deg=({p},{q}) rat={rational} uv=({u},{v}) order={order} ({k},{l}): expected {a:?} got {b:?}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
