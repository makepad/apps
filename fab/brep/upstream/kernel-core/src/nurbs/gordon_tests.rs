
    use super::*;

    /// The polynomial curve of degree `p` on `points` with the clamped uniform knots.
    fn spline(points: &[[f64; 3]], p: usize) -> BSplineCurve {
        let n = points.len();
        let mut knots = vec![0.0; p + 1];
        for i in 1..n - p {
            knots.push(i as f64 / (n - p) as f64);
        }
        knots.extend(vec![1.0; p + 1]);
        let pw = points
            .iter()
            .map(|q| CPoint::from_point(Vec3::new(q[0], q[1], q[2])))
            .collect();
        BSplineCurve::from_gw_nurb(3, &Curve::new(pw, p, knots).unwrap())
    }

    fn line(a: [f64; 3], b: [f64; 3]) -> BSplineCurve {
        spline(&[a, b], 1)
    }

    fn at(s: &Surface, u: f64, v: f64) -> Vec3 {
        let iso = extract_iso_crv(s, v, Direction::U).unwrap();
        iso.eval(u, Side::Left).unwrap()
    }

    #[test]
    fn a_network_of_lines_is_the_bilinear_patch() {
        let k = Kernel::default();
        let p = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [10.0, 10.0, 5.0],
        ];
        let us = [line(p[0], p[1]), line(p[2], p[3])];
        let vs = [line(p[0], p[2]), line(p[1], p[3])];
        let g = gordon(&k, &us, &vs, 1e-6).unwrap().unwrap();
        assert!(g.bound <= 1e-9, "{}", g.bound);
        let s = g.surface.nurb.as_ref().unwrap();
        for (a, b) in [(0.0, 0.0), (0.3, 0.7), (1.0, 0.5), (0.5, 1.0)] {
            let bilinear = |i: usize| {
                (1.0 - b) * ((1.0 - a) * p[0][i] + a * p[1][i])
                    + b * ((1.0 - a) * p[2][i] + a * p[3][i])
            };
            let q = at(s, a, b);
            assert!(
                (q.x - bilinear(0)).abs() < 1e-9
                    && (q.y - bilinear(1)).abs() < 1e-9
                    && (q.z - bilinear(2)).abs() < 1e-9,
                "{q:?} at ({a}, {b})"
            );
        }
    }

    #[test]
    fn a_curved_network_holds_its_curves() {
        let k = Kernel::default();
        // three u-curves and three v-curves of the saddle z = (x - 5)(y - 5) / 10, crossing at
        // their middles (its sections along x and y are lines: each curve is exact)
        let z = |x: f64, y: f64| (x - 5.0) * (y - 5.0) / 10.0;
        let u_curve = |y: f64| {
            spline(
                &[
                    [0.0, y, z(0.0, y)],
                    [5.0, y, z(5.0, y)],
                    [10.0, y, z(10.0, y)],
                ],
                1,
            )
        };
        let v_curve = |x: f64| {
            spline(
                &[
                    [x, 0.0, z(x, 0.0)],
                    [x, 5.0, z(x, 5.0)],
                    [x, 10.0, z(x, 10.0)],
                ],
                1,
            )
        };
        let us = [u_curve(0.0), u_curve(5.0), u_curve(10.0)];
        let vs = [v_curve(0.0), v_curve(5.0), v_curve(10.0)];
        let g = gordon(&k, &us, &vs, 1e-6).unwrap().unwrap();
        assert!(g.bound <= 1e-6, "{}", g.bound);
        // every input curve on the surface at its parameter, certified
        let s = g.surface.nurb.as_ref().unwrap();
        for (c, v) in us.iter().zip([0.0, 0.5, 1.0]) {
            let iso = extract_iso_crv(s, v, Direction::U).unwrap();
            assert!(certified_distance(&iso, c.nurb.as_ref().unwrap()).unwrap() <= 1e-9);
        }
    }

    #[test]
    fn mismatched_networks_are_refused() {
        let k = Kernel::default();
        let p = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [10.0, 10.0, 0.0],
        ];
        // the second v-curve stops short of the second u-curve: no crossing
        let us = [line(p[0], p[1]), line(p[2], p[3])];
        let vs = [line(p[0], p[2]), line(p[1], [10.0, 5.0, 0.0])];
        assert_eq!(
            gordon(&k, &us, &vs, 1e-6).unwrap().unwrap_err(),
            NetworkRefusal::Crossings {
                u: 1,
                v: 1,
                count: 0
            }
        );
        // the u-curves listed out of order
        let vs = [line(p[0], p[2]), line(p[1], p[3])];
        let reversed = [line(p[2], p[3]), line(p[0], p[1])];
        assert_eq!(
            gordon(&k, &reversed, &vs, 1e-6).unwrap().unwrap_err(),
            NetworkRefusal::Order
        );
        // a v-curve crossing the u-curves at different parameters: a gap at the common ones
        let us = [line(p[0], p[1]), line(p[2], p[3])];
        let slanted = [line(p[0], p[2]), line([10.0, 0.0, 0.0], [6.0, 10.0, 0.0])];
        assert!(matches!(
            gordon(&k, &us, &slanted, 1e-6).unwrap().unwrap_err(),
            NetworkRefusal::Gap { .. } | NetworkRefusal::Crossings { .. }
        ));
        // too few curves
        assert!(gordon(&k, &us[..1], &vs, 1e-6).is_err());
    }

    #[test]
    fn a_patchs_iso_curves_give_the_patch_back() {
        // a polynomial patch, cubic in u with two interior knots and a cubic Bezier in v: four
        // u-curves skinned by cubics reproduce its v, and L2 = T exactly, so S is the patch
        let k = Kernel::default();
        let net: Vec<Vec<CPoint>> = (0..6)
            .map(|i| {
                (0..4)
                    .map(|j| {
                        let z = f64::from((i * 7 + j * 3) % 5) - 2.0;
                        CPoint::from_point(Vec3::new(2.0 * f64::from(i), 3.0 * f64::from(j), z))
                    })
                    .collect()
            })
            .collect();
        let third = 1.0 / 3.0;
        let patch = Surface::new(
            net,
            3,
            3,
            vec![0.0, 0.0, 0.0, 0.0, third, 2.0 * third, 1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let iso = |t: f64, dir: Direction| {
            BSplineCurve::from_gw_nurb(3, &extract_iso_crv(&patch, t, dir).unwrap())
        };
        let us: Vec<BSplineCurve> = [0.0, 0.3, 0.7, 1.0].map(|v| iso(v, Direction::U)).to_vec();
        let vs: Vec<BSplineCurve> = [0.0, 0.25, 0.6, 1.0].map(|u| iso(u, Direction::V)).to_vec();
        let g = gordon(&k, &us, &vs, 1e-6).unwrap().unwrap();
        assert!(g.bound <= 1e-9, "{}", g.bound);
        let s = g.surface.nurb.as_ref().unwrap();
        for i in 0..=10 {
            for j in 0..=10 {
                let (a, b) = (f64::from(i) / 10.0, f64::from(j) / 10.0);
                let (p, q) = (at(s, a, b), at(&patch, a, b));
                assert!((p - q).length() < 1e-9, "{p:?} against {q:?} at ({a}, {b})");
            }
        }
    }

    #[test]
    fn a_closed_grid_meets_at_its_corners_once() {
        // three lines each way on the rectangle [0, 10] x [0, 20]: the outer curves meet at
        // their ends, and the inner ones end on the outer ones
        let k = Kernel::default();
        let us: Vec<BSplineCurve> = [0.0, 5.0, 20.0]
            .map(|y| line([0.0, y, 0.0], [10.0, y, 0.0]))
            .to_vec();
        let vs: Vec<BSplineCurve> = [0.0, 4.0, 10.0]
            .map(|x| line([x, 0.0, 0.0], [x, 20.0, 0.0]))
            .to_vec();
        let g = gordon(&k, &us, &vs, 1e-6).unwrap().unwrap();
        assert!(g.bound <= 1e-9, "{}", g.bound);
        let s = g.surface.nurb.as_ref().unwrap();
        for (a, b) in [(0.0, 0.0), (1.0, 1.0), (0.4, 0.25), (0.7, 0.9)] {
            let p = at(s, a, b);
            assert!(p.z.abs() < 1e-9 && (0.0..=10.0).contains(&p.x) && (0.0..=20.0).contains(&p.y));
        }
    }

    #[test]
    fn the_bound_follows_the_networks_size_far_from_the_origin() {
        // the bilinear network far out: its bound follows its own size, not its coordinates
        let k = Kernel::default();
        // 2e5 out: counted on the coordinates, the extraction's rounding alone would be
        // 4 γ_24 2e5 ≈ 2e-9; on the network's size (10) it is below 1e-13, and the nets' own
        // rounding there about 1e-10
        let o = [1.0e5, -2.0e5, 3.0e4];
        let p = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [10.0, 10.0, 5.0],
        ]
        .map(|q| [q[0] + o[0], q[1] + o[1], q[2] + o[2]]);
        let us = [line(p[0], p[1]), line(p[2], p[3])];
        let vs = [line(p[0], p[2]), line(p[1], p[3])];
        let g = gordon(&k, &us, &vs, 1e-6).unwrap().unwrap();
        assert!(g.bound <= 5e-10, "{}", g.bound);
    }

    #[test]
    fn curves_weighted_one_throughout_are_polynomial() {
        // a record spline's kernel curve carries w = 1 on every point: not rational
        let k = Kernel::default();
        let weighted = |a: [f64; 3], b: [f64; 3]| {
            let pw = [a, b]
                .iter()
                .map(|q| CPoint::new(q[0], q[1], q[2], 1.0))
                .collect();
            BSplineCurve::from_gw_nurb(3, &Curve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap())
        };
        let p = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [10.0, 10.0, 5.0],
        ];
        let us = [weighted(p[0], p[1]), weighted(p[2], p[3])];
        let vs = [line(p[0], p[2]), line(p[1], p[3])];
        let g = gordon(&k, &us, &vs, 1e-6).unwrap().unwrap();
        assert!(g.bound <= 1e-9, "{}", g.bound);
        // unequal weights are rational, and refused
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, 1.0),
            CPoint::new(10.0, 0.0, 0.0, 2.0),
        ];
        let rational =
            BSplineCurve::from_gw_nurb(3, &Curve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap());
        assert_eq!(
            gordon(&k, &[rational, us[1].clone()], &vs, 1e-6)
                .unwrap()
                .unwrap_err(),
            NetworkRefusal::Rational
        );
    }

    /// The cubic through `points` at their chord-length parameters, with averaged knots: how an
    /// edit-point curve is fitted, so two curves through points at the same stations but at
    /// different heights are parameterised differently.
    fn ep_curve(points: &[[f64; 3]]) -> BSplineCurve {
        let pts: Vec<Vec3> = points.iter().map(|q| Vec3::new(q[0], q[1], q[2])).collect();
        let mut params = vec![0.0];
        for w in pts.windows(2) {
            if let [a, b] = w {
                params.push(params.last().copied().unwrap() + (*b - *a).length());
            }
        }
        let total = *params.last().unwrap();
        let params: Vec<f64> = params.iter().map(|t| t / total).collect();
        let knots = interp_knot_vector(&params, 3).unwrap();
        let c = through(&pts, &params, &knots, 3).unwrap();
        BSplineCurve::from_gw_nurb(3, &c)
    }

    /// A deck: a roofline and a shoulder through the same five stations along x at different
    /// heights (their chord-length parameters differ at each station), and three sections
    /// across, each ending on the two rails' own points at its station.
    fn deck() -> (Vec<BSplineCurve>, Vec<BSplineCurve>) {
        let xs = [0.0, 10.0, 25.0, 40.0, 50.0];
        let (roof, shoulder) = ([0.0, 6.0, 9.0, 7.0, 5.0], [0.0, 2.0, 1.0, 4.0, 5.0]);
        let rail = |y: f64, z: &[f64; 5]| {
            let pts: Vec<[f64; 3]> = xs.iter().zip(z).map(|(&x, &z)| [x, y, z]).collect();
            ep_curve(&pts)
        };
        let us = vec![rail(0.0, &roof), rail(10.0, &shoulder)];
        let section = |i: usize| {
            let (x, za, zb) = (xs[i], roof[i], shoulder[i]);
            spline(
                &[
                    [x, 0.0, za],
                    [x, 3.0, za + 2.0],
                    [x, 7.0, zb + 2.0],
                    [x, 10.0, zb],
                ],
                3,
            )
        };
        (us, vec![section(0), section(2), section(4)])
    }

    /// Every point of `c` at `n + 1` even steps lies within `bound` of the surface (found by the
    /// kernel's projection, independent of the network's parameters).
    fn on_surface(k: &Kernel, s: &BSplineSurface, c: &BSplineCurve, bound: f64, n: usize) {
        let surf = crate::surface::surface::Surface::from(s.clone());
        let nurb = c.nurb.as_ref().unwrap();
        let (a, b) = nurb.param_bounds();
        for i in 0..=n {
            let t = a + (b - a) * i as f64 / n as f64;
            let q = nurb.eval(t, Side::Left).unwrap();
            let d = crate::query::api_queries::surface_closest_point(k, &surf, q)
                .unwrap()
                .closest
                .distance;
            assert!(
                d <= bound + 1e-9,
                "{q:?} is {d} off the surface (bound {bound})"
            );
        }
    }

    /// The deck: main refuses it (a gap at the mean parameters, though every crossing is
    /// exact); its curves crossing once each and in order, it has a surface, and each of its five
    /// curves lies on it within the bound.
    #[test]
    fn a_deck_whose_crossings_are_not_at_common_parameters_has_a_surface() {
        let k = Kernel::default();
        let (us, vs) = deck();
        let tol = 1e-3;
        let g = gordon(&k, &us, &vs, tol)
            .unwrap()
            .unwrap_or_else(|r| panic!("refused: {r:?}"));
        assert!(g.bound <= tol, "{}", g.bound);
        for c in us.iter().chain(&vs) {
            on_surface(&k, &g.surface, c, g.bound, 20);
        }
    }

    /// The deck's refit, compared with the original rails directly: at every site the refit is
    /// the rail at its monotone map's parameter, so at each common parameter it is the rail's
    /// own crossing.
    #[test]
    fn the_decks_refit_goes_through_the_rails_at_their_crossings() {
        let k = Kernel::default();
        let (us, vs) = deck();
        let net = network(&k, &us, &vs).unwrap().unwrap();
        let (ua, ub) = net.cu[0].param_bounds();
        let own: Vec<Vec<f64>> = net
            .u_cross
            .iter()
            .map(|row| {
                let mut row = row.clone();
                *row.first_mut().unwrap() = ua;
                *row.last_mut().unwrap() = ub;
                row
            })
            .collect();
        let refits = refit_family(&net.cu, &own, &net.u_at, REFIT_FIRST).unwrap();
        let sites = samples(&net.u_at, REFIT_FIRST).unwrap();
        for ((c, ts), r) in net.cu.iter().zip(&own).zip(&refits) {
            let r = r.nurb.as_ref().unwrap();
            for &x in &sites {
                let d = (r.eval(x, Side::Left).unwrap()
                    - c.eval(monotone(&net.u_at, ts, x).unwrap(), Side::Left)
                        .unwrap())
                .length();
                assert!(d < 1e-9, "the refit at {x} is {d} off the rail");
            }
            for (&x, &t) in net.u_at.iter().zip(ts) {
                assert!(sites.contains(&x), "the common parameter {x} is not a site");
                assert_eq!(monotone(&net.u_at, ts, x).unwrap().to_bits(), t.to_bits());
            }
        }
    }

    /// A section crossing the roofline twice is refused, as before.
    #[test]
    fn a_curve_crossing_another_twice_is_still_refused() {
        let k = Kernel::default();
        let us = [
            line([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
            line([0.0, 10.0, 0.0], [10.0, 10.0, 0.0]),
        ];
        // the middle section dips below y = 0 and comes back across it
        let vs = [
            line([0.0, 0.0, 0.0], [0.0, 10.0, 0.0]),
            spline(
                &[
                    [5.0, 0.0, 0.0],
                    [5.0, -4.0, 0.0],
                    [5.0, 4.0, 0.0],
                    [5.0, 10.0, 0.0],
                ],
                3,
            ),
            line([10.0, 0.0, 0.0], [10.0, 10.0, 0.0]),
        ];
        assert!(matches!(
            gordon(&k, &us, &vs, 1e-6).unwrap().unwrap_err(),
            NetworkRefusal::Crossings { u: 0, v: 1, count } if count >= 2
        ));
    }

    /// A network crossing at its common parameters takes the compatible path as it is: the
    /// same surface (net, degrees, knots) and the same bound as building it directly.
    #[test]
    fn a_compatible_network_is_built_as_before() {
        let k = Kernel::default();
        let z = |x: f64, y: f64| (x - 5.0) * (y - 5.0) / 10.0;
        let u_curve = |y: f64| {
            spline(
                &[
                    [0.0, y, z(0.0, y)],
                    [5.0, y, z(5.0, y)],
                    [10.0, y, z(10.0, y)],
                ],
                1,
            )
        };
        let v_curve = |x: f64| {
            spline(
                &[
                    [x, 0.0, z(x, 0.0)],
                    [x, 5.0, z(x, 5.0)],
                    [x, 10.0, z(x, 10.0)],
                ],
                1,
            )
        };
        let us = [u_curve(0.0), u_curve(5.0), u_curve(10.0)];
        let vs = [v_curve(0.0), v_curve(5.0), v_curve(10.0)];
        let g = gordon(&k, &us, &vs, 1e-6).unwrap().unwrap();
        let direct = build(&k, &us, &vs, 1e-6).unwrap().unwrap();
        assert_eq!(g.bound.to_bits(), direct.bound.to_bits());
        let (a, b) = (
            g.surface.nurb.as_ref().unwrap(),
            direct.surface.nurb.as_ref().unwrap(),
        );
        assert_eq!(a.degrees(), b.degrees());
        assert_eq!(a.u_knots(), b.u_knots());
        assert_eq!(a.v_knots(), b.v_knots());
        let bits = |s: &Surface| -> Vec<[u64; 4]> {
            s.rows()
                .flatten()
                .map(|c| [c.x.to_bits(), c.y.to_bits(), c.z.to_bits(), c.w.to_bits()])
                .collect()
        };
        assert_eq!(bits(a), bits(b));
    }

    #[test]
    fn the_monotone_map_goes_through_its_points_and_increases() {
        let (xs, ys) = ([0.0, 0.3, 0.7, 1.0], [0.0, 0.5, 0.6, 1.0]);
        for (x, y) in xs.iter().zip(ys) {
            assert!((monotone(&xs, &ys, *x).unwrap() - y).abs() < 1e-15);
        }
        let mut last = f64::NEG_INFINITY;
        for i in 0..=100 {
            let y = monotone(&xs, &ys, f64::from(i) / 100.0).unwrap();
            assert!(y >= last, "{y} after {last}");
            last = y;
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
