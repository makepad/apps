
    use super::*;
    use crate::geom::vector2d::Vec2;
    use crate::surface::plane::Plane;

    fn plane() -> Surface {
        Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn flags(non_zero_tangents: bool, only_upper_half: bool) -> EvaluateFlags {
        EvaluateFlags {
            u_side: Side::Left,
            v_side: Side::Left,
            only_upper_half,
            non_zero_tangents,
        }
    }

    fn offset(d: f64) -> OffsetSurface {
        let k = Kernel::default();
        OffsetSurface::new(&k, d, plane(), true, crate::geom::extent2d::SS_NONE).unwrap()
    }

    /// #13610's dome: a quadratic net whose first row is the point (0, 0, 1), offset by 0.2.
    /// Indexed `[u][v]`; its pole is the u = 0 row.
    const DOME_13610_ROWS: [[[f64; 3]; 4]; 4] = [
        [
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            [-0.0, 0.0, 1.0],
            [-0.0, 0.0, 1.0],
        ],
        [
            [0.3333333333333333, 0.0, 0.8888888888888888],
            [0.16666666666666669, 0.28867513459481287, 0.8888888888888888],
            [
                -0.16666666666666657,
                0.28867513459481287,
                0.8888888888888888,
            ],
            [
                -0.3333333333333333,
                4.082155997157844e-17,
                0.8888888888888888,
            ],
        ],
        [
            [0.6666666666666666, 0.0, 0.5555555555555556],
            [0.33333333333333337, 0.5773502691896257, 0.5555555555555556],
            [-0.33333333333333315, 0.5773502691896257, 0.5555555555555556],
            [
                -0.6666666666666666,
                8.164311994315688e-17,
                0.5555555555555556,
            ],
        ],
        [
            [1.0, 0.0, 0.0],
            [0.5000000000000001, 0.8660254037844386, 0.0],
            [-0.4999999999999998, 0.8660254037844387, 0.0],
            [-1.0, 1.2246467991473532e-16, 0.0],
        ],
    ];

    fn dome_13610_with(
        rows: &[[[f64; 3]; 4]; 4],
        distance: f64,
        singularities: u32,
    ) -> OffsetSurface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let w = -f64::MAX;
        let net = rows
            .iter()
            .map(|r| r.iter().map(|&[x, y, z]| CPoint::new(x, y, z, w)).collect())
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        let nl = NlSurface::new(net, 2, 2, knots.clone(), knots).unwrap();
        let base = Surface::from(BSplineSurface::from_nurb(nl, false));
        OffsetSurface::new(&Kernel::default(), distance, base, true, singularities).unwrap()
    }

    /// The dome with its pole at u = 0 (`SS_UMIN`).
    fn dome_13610() -> OffsetSurface {
        dome_13610_with(&DOME_13610_ROWS, 0.2, SS_UMIN)
    }

    /// The dome with its rows reversed: the pole at u = 1 (`SS_UMAX`). The base normal flips,
    /// so the distance does too and the offset is the dome's.
    fn dome_13610_reversed() -> OffsetSurface {
        let mut rows = DOME_13610_ROWS;
        rows.reverse();
        dome_13610_with(&rows, -0.2, SS_UMAX)
    }

    /// The dome transposed: the pole at v = 0 (`SS_VMIN`), the distance flipped as above.
    fn dome_13610_transposed() -> OffsetSurface {
        let rows: [[[f64; 3]; 4]; 4] =
            std::array::from_fn(|i| std::array::from_fn(|j| DOME_13610_ROWS[j][i]));
        dome_13610_with(&rows, -0.2, SS_VMIN)
    }

    /// The dome transposed with its columns reversed: the pole at v = 1 (`SS_VMAX`).
    fn dome_13610_transposed_reversed() -> OffsetSurface {
        let rows: [[[f64; 3]; 4]; 4] =
            std::array::from_fn(|i| std::array::from_fn(|j| DOME_13610_ROWS[3 - j][i]));
        dome_13610_with(&rows, 0.2, SS_VMAX)
    }

    /// The dome's limit at its pole (u = 0, v = 0.5): `(0,1).x`, `(1,0).y`, `(1,1).x`.
    const DOME_13610_A: f64 = -0.248_868_406_735_302_2;
    const DOME_13610_B: f64 = 1.279_844_877_855_972;
    const DOME_13610_C: f64 = -3.100_179_375_173_321;

    /// The simple and the exact evaluation at `uv` give `want`, each `((i, j), component,
    /// value)`, within 1e-9.
    fn assert_dome_limit(off: &OffsetSurface, uv: Point2, want: [((usize, usize), usize, f64); 3]) {
        let k = &Kernel::default();
        for m in [
            off.evaluate_simple(k, uv, 1, 1, flags(false, false))
                .unwrap(),
            off.evaluate(k, uv, 1, 1, flags(false, false)).unwrap(),
        ] {
            for ((i, j), c, value) in want {
                let got = [m[i][j].x, m[i][j].y, m[i][j].z][c];
                assert!(
                    (got - value).abs() < 1e-9,
                    "({i},{j})[{c}] = {got}, want {value}"
                );
            }
        }
    }

    /// At a point `uv` of a collapsed boundary, the simple and the exact evaluation give the
    /// regular point, and their first-order outputs are those of the limit (the values at
    /// `inside`, next to the boundary).
    fn assert_collapsed_limit(off: &OffsetSurface, uv: Point2, inside: Point2) {
        let k = &Kernel::default();
        let p = off.evaluate_point(k, uv).unwrap();
        let near = off
            .evaluate_simple(k, inside, 1, 1, flags(false, false))
            .unwrap();
        for m in [
            off.evaluate_simple(k, uv, 1, 1, flags(false, false))
                .unwrap(),
            off.evaluate(k, uv, 1, 1, flags(false, false)).unwrap(),
        ] {
            assert!(
                (p - m[0][0]).length() < 1e-12,
                "the point moved: {:?} vs {p:?}",
                m[0][0]
            );
            for (i, j) in [(1, 0), (0, 1), (1, 1)] {
                assert!(
                    (m[i][j] - near[i][j]).length() < 1e-4,
                    "({i},{j}) not the limit: {:?} vs {:?}",
                    m[i][j],
                    near[i][j]
                );
            }
        }
    }

    #[test]
    fn issue_13610_simple_offset_derivatives_at_a_collapsed_boundary_are_the_limits() {
        let off = dome_13610();
        let uv = Point2::new(0.0, 0.5);
        assert_dome_limit(
            &off,
            uv,
            [
                ((0, 1), 0, DOME_13610_A),
                ((1, 0), 1, DOME_13610_B),
                ((1, 1), 0, DOME_13610_C),
            ],
        );
        assert_collapsed_limit(&off, uv, Point2::new(1e-6, 0.5));
    }

    /// A point within main's boundary tolerance `10 * EFF_ZERO * (1 + span)` of the pole takes
    /// the limit too, where the limit normal is good there.
    #[test]
    fn issue_13610_point_within_the_boundary_tolerance_takes_the_limit() {
        assert_dome_limit(
            &dome_13610(),
            Point2::new(2e-12, 0.5),
            [
                ((0, 1), 0, DOME_13610_A),
                ((1, 0), 1, DOME_13610_B),
                ((1, 1), 0, DOME_13610_C),
            ],
        );
    }

    /// A parameter one rounding step off a pole, on either side of it, gives the offset point
    /// and derivatives of the pole. At `v = 0.5` the dome's generator from the apex is along
    /// `r = (0, sqrt(3) / 6, -1 / 9)` and turns along `(-2 / 3, 0, 0)`, so the base normal
    /// is along their cross product, `(0, 2 / 27, sqrt(3) / 9)`.
    #[test]
    fn issue_13610_point_one_rounding_step_off_a_pole_is_on_the_offset() {
        let k = &Kernel::default();
        let n = Vec3::new(0.0, 2.0 / 27.0, 3.0f64.sqrt() / 9.0)
            .unitize()
            .unwrap();
        let want = Vec3::new(0.0, 0.0, 1.0) + 0.2 * n;
        let (a, b, c) = (DOME_13610_A, DOME_13610_B, DOME_13610_C);
        let tiny = f64::from_bits(1);
        let across_u = |b: f64, c: f64| [((0, 1), 0, a), ((1, 0), 1, b), ((1, 1), 0, c)];
        let across_v = |b: f64, c: f64| [((1, 0), 0, a), ((0, 1), 1, b), ((1, 1), 0, c)];
        for (off, uvs, derivs) in [
            (
                dome_13610(),
                [Point2::new(tiny, 0.5), Point2::new(-tiny, 0.5)],
                across_u(b, c),
            ),
            (
                dome_13610_reversed(),
                [
                    Point2::new(1.0f64.next_down(), 0.5),
                    Point2::new(1.0f64.next_up(), 0.5),
                ],
                across_u(-b, -c),
            ),
            (
                dome_13610_transposed(),
                [Point2::new(0.5, tiny), Point2::new(0.5, -tiny)],
                across_v(b, c),
            ),
            (
                dome_13610_transposed_reversed(),
                [
                    Point2::new(0.5, 1.0f64.next_down()),
                    Point2::new(0.5, 1.0f64.next_up()),
                ],
                across_v(-b, -c),
            ),
        ] {
            for uv in uvs {
                let m = off
                    .evaluate_simple(k, uv, 1, 1, flags(false, false))
                    .unwrap();
                assert!(
                    (m[0][0] - want).length() < 1e-9,
                    "{uv:?}: {:?}, want {want:?}",
                    m[0][0]
                );
                assert_dome_limit(&off, uv, derivs);
            }
        }
    }

    /// Where the normal turns within `10 * EFF_ZERO` of a pole, a point beside it is not given
    /// the pole's limit normal. On the steep patch `B(u, v) = (u v, 100 v, 100 + 5e13 v^2)`,
    /// `[0, 1] x [0, 1e-6]`, whose pole is the `v = 0` row, the unit normal is along
    /// `(0, -a v, 1)` with `a = 1e12`.
    #[test]
    fn issue_13610_point_beside_a_steep_pole_keeps_its_own_normal() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};

        let k = &Kernel::default();
        let c = |x: f64, y: f64, z: f64| CPoint::new(x, y, z, NOW);
        let net = vec![
            vec![c(0.0, 0.0, 100.0), c(0.0, 5e-5, 100.0), c(0.0, 1e-4, 150.0)],
            vec![
                c(0.0, 0.0, 100.0),
                c(5e-7, 5e-5, 100.0),
                c(1e-6, 1e-4, 150.0),
            ],
        ];
        let base = Surface::from(
            BSplineSurface::from_data(
                1,
                2,
                1,
                2,
                3,
                5,
                &net,
                &[0.0, 0.0, 1.0, 1.0],
                &[0.0, 0.0, 0.0, 1e-6, 1e-6, 1e-6],
            )
            .unwrap(),
        );
        let (d, a) = (2.0, 1e12);
        let off = OffsetSurface::new(k, d, base, true, SS_UNKNOWN).unwrap();
        for v in [0.0, 1e-14, 1e-13, 1e-12] {
            let uv = Point2::new(0.5, v);
            let b = Vec3::new(0.5 * v, 100.0 * v, 100.0 + 5e13 * v * v);
            let n = Vec3::new(0.0, -a * v, 1.0).unitize().unwrap();
            // O_u = B_u: the normal does not depend on u. O_v beside the pole is still wrong
            // on the path that runs there (#13610), so it is not asserted.
            let ou = Vec3::new(v, 0.0, 0.0);
            for (hu, hv) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let m = off
                    .evaluate_simple(k, uv, hu, hv, flags(false, false))
                    .unwrap();
                assert!(
                    (m[0][0] - (b + d * n)).length() < 1e-9,
                    "v = {v:e} ({hu},{hv}): {:?}, want {:?}",
                    m[0][0],
                    b + d * n
                );
                if hu == 1 && v > 0.0 {
                    assert!(
                        (m[1][0] - ou).length() < 1e-6,
                        "v = {v:e} ({hu},{hv}): O_u {:?}, want {ou:?}",
                        m[1][0]
                    );
                }
            }
        }
    }

    #[test]
    fn issue_13610_limit_at_the_pole_on_the_upper_u_side() {
        let off = dome_13610_reversed();
        let uv = Point2::new(1.0, 0.5);
        assert_collapsed_limit(&off, uv, Point2::new(1.0 - 1e-6, 0.5));
        assert_dome_limit(
            &off,
            uv,
            [
                ((0, 1), 0, DOME_13610_A),
                ((1, 0), 1, -DOME_13610_B),
                ((1, 1), 0, -DOME_13610_C),
            ],
        );
    }

    #[test]
    fn issue_13610_limit_at_the_pole_on_the_lower_v_side() {
        let off = dome_13610_transposed();
        let uv = Point2::new(0.5, 0.0);
        assert_collapsed_limit(&off, uv, Point2::new(0.5, 1e-6));
        assert_dome_limit(
            &off,
            uv,
            [
                ((1, 0), 0, DOME_13610_A),
                ((0, 1), 1, DOME_13610_B),
                ((1, 1), 0, DOME_13610_C),
            ],
        );
    }

    #[test]
    fn issue_13610_limit_at_the_pole_on_the_upper_v_side() {
        let k = &Kernel::default();
        let off = dome_13610_transposed_reversed();
        let uv = Point2::new(0.5, 1.0);
        let inside = Point2::new(0.5, 1.0 - 1e-6);
        assert_collapsed_limit(&off, uv, inside);
        assert_dome_limit(
            &off,
            uv,
            [
                ((1, 0), 0, DOME_13610_A),
                ((0, 1), 1, -DOME_13610_B),
                ((1, 1), 0, -DOME_13610_C),
            ],
        );
        // the second-order entries, with the upper-half flags that keep the order at two
        let m = off
            .evaluate_simple(k, uv, 2, 2, flags(false, true))
            .unwrap();
        let near = off.evaluate(k, inside, 2, 2, flags(false, true)).unwrap();
        for (i, j) in [(2, 0), (1, 1), (0, 2)] {
            assert!(
                (m[i][j] - near[i][j]).length() <= 1e-4 * (1.0 + near[i][j].length()),
                "({i},{j}) not the limit: {:?} vs {:?}",
                m[i][j],
                near[i][j]
            );
        }
    }

    /// At a corner the record can name the side that is not collapsed: the collapsed side is
    /// read from the base, and the limit is the same.
    #[test]
    fn issue_13610_collapsed_side_at_a_corner_is_read_from_the_base() {
        let off = dome_13610_with(&DOME_13610_ROWS, 0.2, SS_VMIN);
        assert_collapsed_limit(&off, Point2::new(0.0, 0.0), Point2::new(1e-6, 0.0));
        let off = dome_13610_with(&DOME_13610_ROWS, 0.2, SS_UMIN | SS_VMIN);
        assert_collapsed_limit(&off, Point2::new(0.0, 0.0), Point2::new(1e-6, 0.0));
    }

    /// The gate reads the base's record, not the offset's: a record that names no side, its
    /// `copy`, and an offset reversed or swapped after it was built (whose record is not
    /// refreshed) all take the limit.
    #[test]
    fn issue_13610_limit_does_not_depend_on_the_offsets_record() {
        let k = &Kernel::default();
        let dome = [
            ((0, 1), 0, DOME_13610_A),
            ((1, 0), 1, DOME_13610_B),
            ((1, 1), 0, DOME_13610_C),
        ];
        let off = dome_13610_with(&DOME_13610_ROWS, 0.2, crate::geom::extent2d::SS_NONE);
        assert_dome_limit(&off, Point2::new(0.0, 0.5), dome);
        assert_dome_limit(&off.copy(k).unwrap(), Point2::new(0.0, 0.5), dome);

        let mut reversed = dome_13610();
        reversed.reverse(k, SurfParamType::U).unwrap();
        assert_collapsed_limit(
            &reversed,
            Point2::new(1.0, 0.5),
            Point2::new(1.0 - 1e-6, 0.5),
        );

        let mut swapped = dome_13610();
        swapped.swap_uv(k).unwrap();
        assert_dome_limit(
            &swapped,
            Point2::new(0.5, 0.0),
            [
                ((1, 0), 0, DOME_13610_A),
                ((0, 1), 1, DOME_13610_B),
                ((1, 1), 0, DOME_13610_C),
            ],
        );
    }

    type Net13610 = Vec<Vec<[f64; 3]>>;

    fn offset_of_net_13610(net: &Net13610, degree: usize, distance: f64) -> OffsetSurface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let w = -f64::MAX;
        let points = net
            .iter()
            .map(|r| r.iter().map(|&[x, y, z]| CPoint::new(x, y, z, w)).collect())
            .collect();
        let inner = net.len() - degree - 1;
        let mut knots = vec![0.0; degree + 1];
        knots.extend((1..=inner).map(|i| i as f64 / (inner + 1) as f64));
        knots.extend(vec![1.0; degree + 1]);
        let nl = NlSurface::new(points, degree, degree, knots.clone(), knots).unwrap();
        let base = Surface::from(BSplineSurface::from_nurb(nl, false));
        OffsetSurface::new(
            &Kernel::default(),
            distance,
            base,
            true,
            crate::geom::extent2d::SS_NONE,
        )
        .unwrap()
    }

    /// A 5 x 5 net whose last row in v is one apex, the rows' other ends on a curve that is
    /// neither a circle nor planar.
    fn cone_net_13610() -> Net13610 {
        let apex = [0.1, -0.2, 0.3];
        (0..5)
            .map(|i| {
                let a = 0.5 * f64::from(i);
                let c = [
                    1.2 * det::cos(a) * (1.0 + 0.25 * det::sin(2.0 * a)),
                    0.8 * det::sin(a),
                    0.6 + 0.4 * det::sin(1.7 * a + 0.3),
                ];
                (0..5)
                    .map(|j| {
                        let t = 1.0 - f64::from(j) / 4.0;
                        std::array::from_fn(|x| apex[x] + t * (c[x] - apex[x]))
                    })
                    .collect()
            })
            .collect()
    }

    /// A 5 x 5 net whose first row in u is one point and that curves in both directions
    /// and is not a surface of revolution.
    fn general_pole_net_13610() -> Net13610 {
        (0..5)
            .map(|i| {
                let r = f64::from(i);
                (0..5)
                    .map(|j| {
                        let a = 0.9 * f64::from(j);
                        [
                            0.5 * r * det::cos(a) + 0.05 * r * r * f64::from(j),
                            0.4 * r * det::sin(a) + 0.1 * r * r * det::cos(0.7 * a),
                            0.3 * r + 0.15 * r * r * det::sin(2.0 * a) + 0.1 * r * det::cos(a),
                        ]
                    })
                    .collect()
            })
            .collect()
    }

    /// The net with its pole carried to each of the four sides.
    fn net_variants_13610(net: &Net13610) -> Vec<Net13610> {
        let transposed: Net13610 = (0..net[0].len())
            .map(|j| net.iter().map(|row| row[j]).collect())
            .collect();
        let mut out = Vec::new();
        for n in [net, &transposed] {
            let mut reversed = n.clone();
            reversed.reverse();
            out.push(n.clone());
            out.push(reversed);
        }
        out
    }

    /// Past the domain at a pole the offset's normal is the base's at the point the offset
    /// evaluates, as inside the domain. At 178b594fd3d4 the generic body read the limit's
    /// derivatives: a cone-like pole came out reversed on one side, a general pole off by
    /// about `d (n_uv . n) / |B_uv|`.
    #[test]
    fn issue_13610_normal_past_a_clamped_pole_is_the_bases() {
        let k = &Kernel::default();
        let l = Side::Left;
        let mut failures = Vec::new();
        for (name, degree, net) in [
            ("cone", 2, cone_net_13610()),
            ("general", 3, general_pole_net_13610()),
        ] {
            for (v, variant) in net_variants_13610(&net).iter().enumerate() {
                for distance in [0.1, -0.1] {
                    for swap in [false, true] {
                        let mut off = offset_of_net_13610(variant, degree, distance);
                        if swap {
                            off.swap_uv(k).unwrap();
                        }
                        let record = base_singularities(k, &off.surface).unwrap();
                        let dom = off.surface.natural_uv_domain_with_nurb(k).unwrap();
                        let (su, sv) = (dom.x_length(), dom.y_length());
                        let (u0, u1) = (dom.u_min(), dom.u_max());
                        let (v0, v1) = (dom.v_min(), dom.v_max());
                        let mut asked = Vec::new();
                        let across_u = [
                            (u0 - 0.5 * su, record & SS_UMIN),
                            (u1 + 0.5 * su, record & SS_UMAX),
                        ];
                        for (u, bit) in across_u {
                            if bit != 0 {
                                for pv in [0.5 * (v0 + v1), v0 - 0.5 * sv, v1 + 0.5 * sv] {
                                    asked.push(Point2::new(u, pv));
                                }
                            }
                        }
                        let across_v = [
                            (v0 - 0.5 * sv, record & SS_VMIN),
                            (v1 + 0.5 * sv, record & SS_VMAX),
                        ];
                        for (pv, bit) in across_v {
                            if bit != 0 {
                                for u in [0.5 * (u0 + u1), u0 - 0.5 * su, u1 + 0.5 * su] {
                                    asked.push(Point2::new(u, pv));
                                }
                            }
                        }
                        if asked.is_empty() {
                            failures.push(format!(
                                "{name} variant {v} d {distance} swap {swap}: no pole recorded"
                            ));
                        }
                        for uv in asked {
                            let eu = off.evaluated_uv(k, uv).unwrap();
                            let want = off.evaluate_normal(k, eu, l, l).unwrap();
                            let inward = Point2::new(
                                eu.x + if eu.x - u0 < u1 - eu.x {
                                    1e-7 * su
                                } else {
                                    -1e-7 * su
                                },
                                eu.y + if eu.y - v0 < v1 - eu.y {
                                    1e-7 * sv
                                } else {
                                    -1e-7 * sv
                                },
                            );
                            let inside = off.evaluate_normal(k, inward, l, l).unwrap();
                            let mut ext = off.copy(k).unwrap();
                            let got = [
                                off.evaluate_normal(k, uv, l, l).unwrap(),
                                ext.evaluate_normal_extending(k, uv, l, l).unwrap(),
                                OffsetEval::new(&off).evaluate_normal(k, uv, l, l).unwrap(),
                            ];
                            for (which, n) in got.into_iter().enumerate() {
                                if (n - want).length() > 1e-12 || (n - inside).length() > 1e-5 {
                                    failures.push(format!(
                                        "{name} variant {v} d {distance} swap {swap} at ({:.3}, {:.3}) path {which}: {n:?} want {want:?}",
                                        uv.x, uv.y
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{} failures:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    /// Past the domain at a regular boundary point nothing is taken from a limit: the
    /// generic body answers, as before.
    #[test]
    fn issue_13610_normal_past_a_regular_boundary_is_the_generic_bodys() {
        let k = &Kernel::default();
        let off = dome_13610();
        let uv = Point2::new(1.5, 0.5);
        let want =
            base_evaluate_normal(k, &OffsetEval::new(&off), uv, Side::Left, Side::Left).unwrap();
        let got = off.evaluate_normal(k, uv, Side::Left, Side::Left).unwrap();
        assert!((got - want).length() < 1e-15, "{got:?} want {want:?}");
    }

    /// Where the pole probe cannot run (offsets nested three deep: the nested base is
    /// refused) the generic body answers or reports as before, never the probe's error.
    #[test]
    fn issue_13610_normal_past_a_pole_the_probe_cannot_take_is_the_generic_bodys() {
        let k = &Kernel::default();
        let inner = OffsetSurface::new(
            k,
            0.1,
            Surface::from(dome_13610()),
            true,
            crate::geom::extent2d::SS_NONE,
        )
        .unwrap();
        let off = OffsetSurface::new(
            k,
            0.1,
            Surface::from(inner),
            true,
            crate::geom::extent2d::SS_NONE,
        )
        .unwrap();
        for uv in [Point2::new(-0.5, 0.5), Point2::new(-0.5, 1.5)] {
            let want = base_evaluate_normal(k, &OffsetEval::new(&off), uv, Side::Left, Side::Left);
            let got = off.evaluate_normal(k, uv, Side::Left, Side::Left);
            assert_eq!(format!("{got:?}"), format!("{want:?}"));
        }
    }

    /// A third-order limit needs base derivatives of order 5, past the evaluator's largest
    /// order: the request keeps main's path and values (not the limits, #13610 stays open
    /// for them), recorded on main cc04a168c4e.
    #[test]
    fn issue_13610_third_order_request_at_a_pole_keeps_its_status() {
        let k = &Kernel::default();
        let off = dome_13610();
        let uv = Point2::new(0.0, 0.5);
        let m = off
            .evaluate_simple(k, uv, 3, 0, flags(false, false))
            .unwrap();
        assert!((m[0][0] - off.evaluate_point(k, uv).unwrap()).length() < 1e-12);
        assert!(
            (m[1][0].y - 1.154_697_275_438_388).abs() < 1e-12,
            "{:?}",
            m[1][0]
        );
        let d3 = -1.103_243_879_687_360_9e22;
        assert!((m[3][0].y - d3).abs() < 1e-9 * d3.abs(), "{:?}", m[3][0]);
    }

    /// An offset of the dome in a twist volume (`SrfInVolume`, which reports its order cap 3
    /// as invalid input): first order takes the limit; second order keeps main's values,
    /// recorded on main cc04a168c4e, instead of failing.
    #[test]
    fn issue_13610_srf_in_volume_pole_declines_where_the_base_stops_at_order_3() {
        use crate::surface::srf_in_volume::SrfInVolume;
        use crate::surface::twist_volume::TwistVolume;
        let k = &Kernel::default();
        let volume = TwistVolume::create(Vec3::ZERO, Vec3::Z, Vec3::X, 4.0, 1e-3);
        let base = SrfInVolume::new(k, dome_13610().base_surface().clone(), true, volume, 0, 3);
        let base = Surface::from(base.unwrap());
        let off = OffsetSurface::new(k, 0.2, base, true, SS_UMIN).unwrap();
        let uv = Point2::new(0.0, 0.5);
        let e = off
            .base_surface()
            .evaluate_simple(k, uv, 4, 4, flags(false, true))
            .unwrap_err();
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        let near = off
            .evaluate_simple(k, Point2::new(1e-6, 0.5), 1, 1, flags(false, false))
            .unwrap();
        for (hu, hv) in [(1, 0), (0, 1)] {
            let m = off
                .evaluate_simple(k, uv, hu, hv, flags(false, false))
                .unwrap();
            assert!(
                (m[hu][hv] - near[hu][hv]).length() < 1e-4,
                "({hu},{hv}) {:?} vs {:?}",
                m[hu][hv],
                near[hu][hv]
            );
        }
        let m = off
            .evaluate_simple(k, uv, 1, 1, flags(false, false))
            .unwrap();
        let main_d11 = -30_165_867_485.733_59;
        assert!(
            (m[1][1].y - main_d11).abs() < 1e-9 * main_d11.abs(),
            "{:?}",
            m[1][1]
        );
    }

    /// The same decline when the `SrfInVolume` base is wrapped in a `CurveBounded`.
    #[test]
    fn issue_13610_wrapped_srf_in_volume_pole_declines_where_the_base_stops_at_order_3() {
        use crate::surface::curve_bounded_surface::CurveBoundedSurface;
        use crate::surface::srf_in_volume::SrfInVolume;
        use crate::surface::twist_volume::TwistVolume;
        let k = &Kernel::default();
        let volume = TwistVolume::create(Vec3::ZERO, Vec3::Z, Vec3::X, 4.0, 1e-3);
        let base = SrfInVolume::new(k, dome_13610().base_surface().clone(), true, volume, 0, 3);
        let wrapped =
            CurveBoundedSurface::new(Surface::from(base.unwrap()), Vec::new(), Vec::new(), true)
                .unwrap();
        let off = OffsetSurface::new(k, 0.2, Surface::from(wrapped), true, SS_UMIN).unwrap();
        let m = off
            .evaluate_simple(k, Point2::new(0.0, 0.5), 1, 1, flags(false, false))
            .unwrap();
        let main_d11 = -30_165_867_485.733_59;
        assert!(
            (m[1][1].y - main_d11).abs() < 1e-9 * main_d11.abs(),
            "{:?}",
            m[1][1]
        );
    }

    /// Where the limit declines, the request keeps main's status, recorded on main
    /// cc04a168c4e: `|G|` below the tolerance (a pole whose first two rows coincide), both
    /// sides collapsed (a corner), and neither side collapsed (`Bu` vanishing at one boundary
    /// point only, where main's values are huge).
    #[test]
    fn issue_13610_limit_declines_keep_mains_status() {
        let k = &Kernel::default();
        let no_normal = |off: &OffsetSurface, uv: Point2| {
            for (hu, hv, upper) in [(1, 1, false), (2, 2, true)] {
                let e = off
                    .evaluate_simple(k, uv, hu, hv, flags(false, upper))
                    .unwrap_err();
                assert_eq!(
                    e.surface_failure(),
                    Some(&SurfaceFailure::NoNormal),
                    "({hu},{hv},{upper})"
                );
            }
        };
        let mut rows = DOME_13610_ROWS;
        rows[1] = rows[0];
        no_normal(&dome_13610_with(&rows, 0.2, SS_UMIN), Point2::new(0.0, 0.5));

        let mut rows = DOME_13610_ROWS;
        for row in &mut rows {
            row[0] = DOME_13610_ROWS[0][0];
        }
        no_normal(
            &dome_13610_with(&rows, 0.2, SS_UMIN | SS_VMIN),
            Point2::new(0.0, 0.0),
        );

        let c = [0.0, 1.0, 2.0, 3.0];
        let mut rows: [[[f64; 3]; 4]; 4] =
            std::array::from_fn(|i| std::array::from_fn(|j| [c[i], c[j], 0.0]));
        for (j, p) in rows[1].iter_mut().enumerate() {
            let s = if j >= 2 { -1.0 } else { 1.0 };
            *p = [s * 0.25, c[j], s * 0.1];
        }
        let off = dome_13610_with(&rows, 0.2, SS_UMIN);
        let m = off
            .evaluate_simple(k, Point2::new(0.0, 0.5), 1, 1, flags(false, false))
            .unwrap();
        let main_d10 = 20_062_695_924.764_893;
        assert!(
            (m[1][0].x - main_d10).abs() < 1e-9 * main_d10,
            "{:?}",
            m[1][0]
        );
    }

    /// An offset by 2 of a Step-wrapped base, whose evaluator stops at order 3, with its
    /// record built from the base.
    fn step_offset_13610(base: Surface) -> OffsetSurface {
        use crate::surface::surface::p1::StepSurface;
        let k = Kernel::default();
        let base = Surface::from(StepSurface::new(base, true).unwrap());
        OffsetSurface::new(&k, 2.0, base, true, SS_UNKNOWN).unwrap()
    }

    /// At a pole of a base that stops at order 3: `evaluate_point` is within 1e-6 of
    /// `want_point`; requests of orders 0 and 1 succeed with that point (to 1e-12) and first
    /// derivatives within 1e-6 of those at `inside`; second-order ones need the base's order
    /// 4, so the limit declines and they keep main's status, `NoNormal`.
    fn assert_capped_base_pole(off: &OffsetSurface, uv: Point2, inside: Point2, want_point: Vec3) {
        let k = &Kernel::default();
        assert_eq!(
            off.base_surface()
                .evaluate_simple(k, uv, 4, 4, flags(false, true))
                .unwrap_err()
                .surface_failure(),
            Some(&SurfaceFailure::DerivativeOrderTooHigh { max: 3 })
        );
        let point = off.evaluate_point(k, uv).unwrap();
        assert!((point - want_point).length() < 1e-6, "point {point:?}");
        for (hu, hv, upper) in [(0, 0, false), (1, 0, false), (0, 1, false), (1, 1, true)] {
            let m = off
                .evaluate_simple(k, uv, hu, hv, flags(false, upper))
                .unwrap();
            let near = off
                .evaluate_simple(k, inside, hu, hv, flags(false, upper))
                .unwrap();
            assert!(
                (m[0][0] - point).length() < 1e-12,
                "({hu},{hv}) point {:?} vs {point:?}",
                m[0][0]
            );
            for (i, j) in [(1, 0), (0, 1)] {
                if i <= hu && j <= hv {
                    assert!(
                        (m[i][j] - near[i][j]).length() < 1e-6,
                        "({hu},{hv}): ({i},{j}) {:?} vs {:?}",
                        m[i][j],
                        near[i][j]
                    );
                }
            }
        }
        for (hu, hv, upper) in [(1, 1, false), (2, 2, true), (2, 0, true), (0, 2, true)] {
            let e = off
                .evaluate_simple(k, uv, hu, hv, flags(false, upper))
                .unwrap_err();
            assert_eq!(
                e.surface_failure(),
                Some(&SurfaceFailure::NoNormal),
                "({hu},{hv},{upper})"
            );
        }
    }

    #[test]
    fn issue_13610_step_wrapped_sphere_pole_declines_where_the_base_stops_at_order_3() {
        use crate::surface::sphere::{Sphere, SphereOptions};
        let sphere = Sphere::new(
            &Kernel::default(),
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0),
            5.0,
            SphereOptions::default(),
        )
        .unwrap();
        let off = step_offset_13610(Surface::from(sphere));
        assert_eq!(off.singularities() & (SS_VMIN | SS_VMAX), SS_VMIN | SS_VMAX);
        assert_capped_base_pole(
            &off,
            Point2::new(60.0, 90.0),
            Point2::new(60.0, 90.0 - 1e-6),
            Vec3::new(0.0, 0.0, 7.0),
        );
        assert_capped_base_pole(
            &off,
            Point2::new(60.0, -90.0),
            Point2::new(60.0, -90.0 + 1e-6),
            Vec3::new(0.0, 0.0, -7.0),
        );
    }

    /// The apex of a Step-wrapped cone: main's `evaluate_simple` fails there at every order
    /// (`NoNormal`) while its `evaluate_point` succeeds; orders 0 and 1 now take the limit
    /// along the ruling and agree with `evaluate_point`.
    #[test]
    fn issue_13610_step_wrapped_cone_apex_declines_where_the_base_stops_at_order_3() {
        use crate::surface::cone::Cone;
        let cone = Cone::new_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            3.0,
            0.0,
            0.0,
            360.0,
            4.0,
            false,
            false,
            false,
        );
        let off = step_offset_13610(Surface::from(cone));
        assert_ne!(off.singularities() & SS_VMAX, 0);
        // the apex (0, 0, 4) plus 2 along the ruling's normal (4 cos 60, 4 sin 60, 3) / 5
        let (c, s) = (0.5, 0.866_025_403_784_438_6);
        assert_capped_base_pole(
            &off,
            Point2::new(60.0, 4.0),
            Point2::new(60.0, 4.0 - 1e-6),
            Vec3::new(1.6 * c, 1.6 * s, 5.2),
        );
    }

    #[test]
    fn plane_offset_point_and_derivatives() {
        let k = &Kernel::default();
        let off = offset(2.0);
        let p = off.evaluate_point(k, Point2::new(0.25, 0.5)).unwrap();
        assert_eq!(p, Vec3::new(0.25, 0.5, 2.0));
        let d = off
            .evaluate(k, Point2::new(0.25, 0.5), 1, 1, flags(true, false))
            .unwrap();
        assert_eq!(d[0][0], Vec3::new(0.25, 0.5, 2.0));
        assert_eq!(d[1][0], Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(d[0][1], Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(d[1][1], Vec3::ZERO);
    }

    #[test]
    fn too_many_derivatives_and_clamping() {
        let k = &Kernel::default();
        let off = offset(-1.0);
        assert!(off
            .evaluate(k, Point2::new(0.5, 0.5), 2, 2, flags(true, false))
            .is_err());
        // outside the domain without extension: clamped
        let p = off.evaluate_point(k, Point2::new(2.0, -1.0)).unwrap();
        assert_eq!(p, Vec3::new(1.0, 0.0, -1.0));
        assert_eq!(off.degree(), 3);
    }

    #[test]
    fn upper_half_with_unequal_orders_writes_past_the_array() {
        let k = &Kernel::default();
        let off = offset(1.0);
        let r = off.evaluate(k, Point2::new(0.5, 0.5), 0, 2, flags(true, true));
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
    }

    /// check-once: an offset surface has a content and an evaluation digest, so an edge's gap
    /// to a face on it is sampled once and the body check keeps the face clean: the same for its
    /// copy, another for another distance, base or extension.
    #[test]
    fn an_offset_surface_has_a_digest() {
        use crate::geom::content::{Content, Digest};
        let k = Kernel::default();
        let content = |s: &Surface| {
            let mut d = Digest::new();
            s.content(&mut d).map(|()| d.finish())
        };
        let eval = |s: &Surface| {
            let mut d = Digest::new();
            s.eval_content(&mut d).map(|()| d.finish())
        };
        let a = Surface::from(offset(2.0));
        assert!(content(&a).is_some(), "an offset of a plane has a digest");
        assert!(eval(&a).is_some(), "and an evaluation digest");
        assert_eq!(content(&a), content(&a.clone()), "its copy has the same");
        assert_eq!(eval(&a), eval(&a.clone()));
        let other = Surface::from(offset(3.0));
        assert_ne!(content(&a), content(&other), "another distance");
        assert_ne!(eval(&a), eval(&other));
        let moved = Surface::from(
            OffsetSurface::new(
                &k,
                2.0,
                Surface::from(Plane::new(
                    Vec3::new(0.0, 0.0, 1.0),
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                    Vec2::new(1.0, 1.0),
                    &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
                )),
                true,
                crate::geom::extent2d::SS_NONE,
            )
            .unwrap(),
        );
        assert_ne!(content(&a), content(&moved), "another base");
        assert_ne!(eval(&a), eval(&moved));
        let extended = offset(2.0);
        extended.pending_extension.set(Some(Box::new(plane())));
        let extended = Surface::from(extended);
        assert_ne!(content(&a), content(&extended), "another extension");
        assert_ne!(eval(&a), eval(&extended));
    }

    #[test]
    fn nested_offsets_add_and_twice_nested_fails() {
        let k = Kernel::default();
        let inner = offset(1.0);
        let outer = OffsetSurface::new(&k, 2.0, Surface::from(inner), true, SS_UNKNOWN).unwrap();
        let p = outer.evaluate_point(&k, Point2::new(0.5, 0.5)).unwrap();
        assert_eq!(p, Vec3::new(0.5, 0.5, 3.0));
        let twice = OffsetSurface::new(&k, 1.0, Surface::from(outer), true, SS_UNKNOWN).unwrap();
        assert!(twice.evaluate_point(&k, Point2::new(0.5, 0.5)).is_err());
    }

    /// A nested offset's base point is the inner offset's point, where its flattened distance
    /// (here zero) would put the centre.
    #[test]
    fn a_nested_offsets_base_point_is_the_inner_offset_not_the_flattened_one() {
        let k = Kernel::default();
        let inner = OffsetSurface::new(&k, 2.0, plane(), true, SS_UNKNOWN).unwrap();
        let outer = OffsetSurface::new(&k, -2.0, Surface::from(inner), true, SS_UNKNOWN).unwrap();
        let uv = Point2::new(0.5, 0.5);
        let centre = outer.evaluate_point(&k, uv).unwrap();
        assert!(
            (centre - Vec3::new(0.5, 0.5, 0.0)).length() < 1e-12,
            "{centre:?}"
        );
        let base = outer.base_point_extending_for_call(&k, uv).unwrap();
        assert!(
            (base - Vec3::new(0.5, 0.5, 2.0)).length() < 1e-12,
            "{base:?}"
        );
    }

    #[test]
    fn constructor_bounds_nesting_before_domain_queries() {
        let k = Kernel::default();
        let mut surface = plane();
        for _ in 0..MAX_SURFACE_NESTING {
            surface = OffsetSurface::new(&k, 1.0, surface, true, 0)
                .unwrap()
                .into();
        }
        assert_eq!(
            surface.natural_uv_domain_if_built(),
            plane().natural_uv_domain_if_built()
        );
        let copy = surface.clone();
        assert!(matches!(
            OffsetSurface::new(&k, 1.0, surface, true, 0),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            crate::surface::surface::p1::StepSurface::new(copy, true),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    fn face_owned(s: Surface) -> Surface {
        let mut s = s;
        s.set_owner(Some(ObjectRef {
            type_code: crate::geom::assert_array::labels::FACE_TYPE,
            key: ObjectKey(0),
        }));
        s
    }

    fn is_face_tolerance<T>(r: &Result<T>) -> bool {
        matches!(
            r,
            Err(SolidError::Unported {
                unit: "topology.face_p2",
                ..
            })
        )
    }

    /// A face-owned offset asks its face for the box expansion (through the base's
    /// owner chain upstream), as a face-owned B-spline does; it never falls back to
    /// the default zone tolerance.
    #[test]
    fn face_owned_box_expansion_needs_the_face_tolerance() {
        let k = Kernel::default();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let off = face_owned(Surface::from(offset(2.0)));
        assert!(is_face_tolerance(&off.calculate_bounding_box(
            &k,
            &dom,
            [true, false, false],
            true
        )));
        assert!(is_face_tolerance(&off.calculate_bounding_box(
            &k,
            &dom,
            [false, false, true],
            true
        )));
        // no expansion, no tolerance: the box is computed
        assert!(off.is_planar(&k, 1e-6).is_ok());
        assert!(off
            .calculate_bounding_box(&k, &dom, [true, true, true], false)
            .is_ok());

        // a nested offset passes the face down to its base
        let nested = OffsetSurface::new(&k, 1.0, Surface::from(offset(2.0)), true, 0).unwrap();
        let nested = face_owned(Surface::from(nested));
        assert!(is_face_tolerance(&nested.calculate_bounding_box(
            &k,
            &dom,
            [true, false, false],
            true
        )));

        // without a face the base's default expansion is used
        let free = Surface::from(offset(2.0));
        assert!(free
            .calculate_bounding_box(&k, &dom, [true, true, true], true)
            .is_ok());
    }

    fn base_of(s: &Surface) -> &Surface {
        match s.kind() {
            SurfaceKind::OffsetSurface(o) => o.base_surface(),
            _ => panic!("not an offset"),
        }
    }

    /// An owning offset is its base's owner (`m_pSurface->SetOwner(this)`), so the
    /// base's `GetFace()` follows the offset's owner chain at every nesting level; a
    /// copy re-owns its base without a face; a shared base keeps its caller's owner.
    #[test]
    fn owned_base_follows_the_owner_chain() {
        use crate::surface::surface::p1::zone_tol_3d;
        let k = Kernel::default();
        let face = ObjectRef {
            type_code: crate::geom::assert_array::labels::FACE_TYPE,
            key: ObjectKey(3),
        };
        let inner = Surface::from(OffsetSurface::new(&k, 1.0, plane(), true, 0).unwrap());
        assert_eq!(base_of(&inner).owner(), Some(BASE_OWNER));
        assert_eq!(base_of(&inner).face().unwrap(), None);

        let mut outer = Surface::from(OffsetSurface::new(&k, 1.0, inner, true, 0).unwrap());
        outer.set_owner(Some(face));
        let mid = base_of(&outer);
        assert_eq!(mid.owner(), Some(BASE_OWNER));
        assert_eq!(mid.face().unwrap(), Some(face));
        assert_eq!(base_of(mid).face().unwrap(), Some(face));
        // the solver's loose tolerance asks the face (GetZoneTol3d(GetOwner()))
        assert!(is_face_tolerance(&zone_tol_3d(&k, base_of(mid))));

        // the copy constructor resets the owner; the copy still owns its bases
        let copy = outer.clone();
        assert_eq!(copy.owner(), None);
        assert_eq!(base_of(&copy).owner(), Some(BASE_OWNER));
        assert_eq!(base_of(base_of(&copy)).face().unwrap(), None);

        outer.set_owner(None);
        assert_eq!(base_of(base_of(&outer)).face().unwrap(), None);

        // a non-owning offset shares its caller's surface, owner included; its copy
        // reruns GetSingularities on that surface, which asks the caller's face
        let mut caller = plane();
        caller.set_owner(Some(face));
        let shared = OffsetSurface::new(&k, 1.0, caller.clone_keeping_owner(), false, 0).unwrap();
        assert_eq!(shared.base_surface().owner(), Some(face));
        assert!(is_face_tolerance(&shared.copy(&k)));
        caller.set_owner(Some(BASE_OWNER));
        let shared = OffsetSurface::new(&k, 1.0, caller.clone_keeping_owner(), false, 0).unwrap();
        let copy = shared.copy(&k).unwrap();
        assert_eq!(copy.base_surface().owner(), Some(BASE_OWNER));
    }

    #[test]
    fn default_singularities_come_from_the_base() {
        let k = Kernel::default();
        let off = OffsetSurface::new(&k, 1.0, plane(), true, SS_UNKNOWN).unwrap();
        let base = plane()
            .get_singularities(&k, false, false)
            .unwrap()
            .singular;
        assert_eq!(off.singularities(), base);
        assert_eq!(off.singularities(), crate::geom::extent2d::SS_NONE);
    }

    #[test]
    fn transform_needs_an_owned_base_and_uniform_scale() {
        let k = Kernel::default();
        let mut off =
            OffsetSurface::new(&k, 1.0, plane(), false, crate::geom::extent2d::SS_NONE).unwrap();
        let id = Axis2Placement::default();
        assert!(off.transform(&k, &id, None).is_ok());
        assert!(off
            .transform(&k, &id, Some(Vec3::new(1.0, 2.0, 1.0)))
            .is_err());
        assert!(off.swap_uv(&k).is_err());
    }

    /// An offset over a lazy analytic base (a cylinder or torus built without its NURB,
    /// as the B-rep reader's recogniser leaves them) answers the natural domain of the
    /// NURB its base makes, as upstream's `GetNaturalUVDomain` does through the base's
    /// `GetOrCreateGwNurbPointer`; the kernel-free path would answer the NURB-less base's
    /// empty domain.
    #[test]
    fn offset_of_a_lazy_base_reads_the_made_nurb_domain() {
        use crate::surface::cone::Cone;
        use crate::surface::torus::{Torus, TorusOptions};
        let k = Kernel::default();
        let (o, x, y) = (
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let cylinder = Surface::from(Cone::new_bounded(
            o, x, y, 2.0, 2.0, 0.0, 270.0, 3.0, false, false, false,
        ));
        let torus = Surface::from(
            Torus::new(
                &k,
                o,
                x,
                y,
                Extent2d::from_bounds(0.0, 0.0, 180.0, 180.0),
                3.0,
                1.0,
                TorusOptions {
                    swap_uv: false,
                    inside_out: false,
                    circle_nurb: None,
                },
            )
            .unwrap(),
        );
        let empty = Extent2d::from_bounds(0.0, 0.0, 0.0, 0.0);
        for (name, base) in [("cylinder", cylinder), ("torus", torus)] {
            assert_eq!(
                base.natural_uv_domain_if_built(),
                empty,
                "{name}: the base starts lazy"
            );
            let want = base.natural_uv_domain_with_nurb(&k).unwrap();
            assert_ne!(want, empty, "{name}: the made NURB has a domain");
            let off = Surface::from(OffsetSurface::new(&k, 0.5, base, true, SS_UNKNOWN).unwrap());
            assert_eq!(off.natural_uv_domain_with_nurb(&k).unwrap(), want, "{name}");
        }
    }

    /// Two copies of one offset of a half cylinder (r 5, offset 4) evaluated beyond both
    /// ends of its arc, one straight at the farther points, the other after two nearer
    /// ones first (tangency-labs/solidcore#419, WR-458): upstream's extension reached
    /// one domain size past the first point, so the copies disagreed; extended from the
    /// base, the same points give the same extension.
    fn offset_extension_gap() -> f64 {
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let mut half = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            5.0,
            0.0,
            180.0,
            10.0,
            false,
            false,
            false,
        );
        half.make_nurb(&k).unwrap();
        let half = Surface::from(half);
        let d = half.natural_uv_domain_with_nurb(&k).unwrap();
        let len = d.max().x - d.min().x;
        let v = 0.5 * (d.min().y + d.max().y);
        let make = || {
            let mut o =
                OffsetSurface::new(&k, 4.0, half.clone(), true, crate::geom::extent2d::SS_NONE)
                    .unwrap();
            o.set_allow_extension(true);
            o
        };
        let (mut first, mut second) = (make(), make());
        for u in [d.max().x + 0.067 * len, d.min().x - 0.067 * len] {
            first
                .evaluate_point_extending(&k, Point2::new(u, v))
                .unwrap();
        }
        let mut gap: f64 = 0.0;
        for u in [d.max().x + 0.116 * len, d.min().x - 0.116 * len] {
            let uv = Point2::new(u, v);
            let b = second.evaluate_point_extending(&k, uv).unwrap();
            let a = first.evaluate_point_extending(&k, uv).unwrap();
            gap = gap.max((a - b).length());
        }
        gap
    }

    #[test]
    fn issue_419_offset_extension_does_not_depend_on_evaluation_order() {
        let fixed = offset_extension_gap();
        assert!(fixed < 1e-9, "fixed copies disagree by {fixed}");
    }

    /// The farthest two copies of an offset (4) of `base` disagree at points 0.3 and 0.9
    /// domains past each end of `u`, one copy first extended 1.5 domains out (two domains
    /// each side), the other only as far as the point asked (one domain): whether the
    /// extension's parameters depend on how far it reaches.
    fn extent_gap(base: &Surface) -> f64 {
        let k = Kernel::default();
        let d = base.natural_uv_domain_with_nurb(&k).unwrap();
        let len = d.max().x - d.min().x;
        let v = 0.5 * (d.min().y + d.max().y);
        let make = || {
            let mut o =
                OffsetSurface::new(&k, 4.0, base.clone(), true, crate::geom::extent2d::SS_NONE)
                    .unwrap();
            o.set_allow_extension(true);
            o
        };
        let mut far = make();
        for u in [d.max().x + 1.5 * len, d.min().x - 1.5 * len] {
            far.evaluate_point_extending(&k, Point2::new(u, v)).unwrap();
        }
        let mut gap: f64 = 0.0;
        for f in [0.3, 0.9] {
            for u in [d.max().x + f * len, d.min().x - f * len] {
                let uv = Point2::new(u, v);
                let mut near = make();
                let b = near.evaluate_point_extending(&k, uv).unwrap();
                let a = far.evaluate_point_extending(&k, uv).unwrap();
                let apart = (a - b).length();
                assert!(apart.is_finite(), "{a:?} and {b:?} at {uv:?}");
                gap = gap.max(apart);
            }
        }
        gap
    }

    /// #18921, #21274: an extension evaluates the same at a point however far it was
    /// extended before, on both paths (a cylinder continuing as itself, a B-spline by G1R):
    /// a copy first extended 1.5 domains each way against a fresh one at 0.3 and 0.9.
    #[test]
    fn offset_extension_parameters_do_not_depend_on_its_extent() {
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let mut quarter = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            5.0,
            0.0,
            90.0,
            10.0,
            false,
            false,
            false,
        );
        quarter.make_nurb(&k).unwrap();
        let cyl = extent_gap(&Surface::from(quarter));
        let bspline = extent_gap(&biquadratic_base());
        assert!(
            cyl < 1e-9 && bspline < 1e-9,
            "cylinder {cyl}, B-spline {bspline}"
        );
    }

    /// #18921: the offset of a B-spline cone whose `u = 0` row is its apex extends past
    /// its domain. The closedness test of the extension fails its derivative angle at
    /// the apex once it has stored the copy to extend; as upstream's second call, the
    /// extension carries on with that copy rather than refusing the point.
    #[test]
    fn offset_of_a_cone_with_an_apex_row_extends() {
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let rows = [
            [[0.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
            [
                [0.5, 0.0, 0.5],
                [0.353_553_390_593_273_8, 0.353_553_390_593_273_73, 0.5],
                [3.061_616_997_868_383e-17, 0.5, 0.5],
            ],
            [
                [1.0, 0.0, 0.0],
                [
                    core::f64::consts::FRAC_1_SQRT_2,
                    0.707_106_781_186_547_5,
                    0.0,
                ],
                [6.123_233_995_736_766e-17, 1.0, 0.0],
            ],
        ];
        let net: Vec<Vec<CPoint>> = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|p| CPoint::new(p[0], p[1], p[2], NOW))
                    .collect()
            })
            .collect();
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let base = Surface::from(
            BSplineSurface::from_data(2, 2, 2, 2, 5, 5, &net, &knots, &knots).unwrap(),
        );
        for d in [0.1, -0.1] {
            for (u, v) in [(1.3, -0.2), (0.5, -0.3), (1.2, 0.5), (0.5, 1.4)] {
                let mut o = OffsetSurface::new(&k, d, base.clone(), true, SS_UNKNOWN).unwrap();
                o.set_allow_extension(true);
                let p = o.evaluate_point_extending(&k, Point2::new(u, v));
                assert!(p.is_ok(), "d {d} at ({u}, {v}): {p:?}");
            }
        }
    }

    // ---- WR-160 / WR-161: corrected third-derivative terms --------------------------------

    /// The biquadratic Bezier base `B(u, v) = (u + u^2 v, v + u v^2, u v)` over
    /// `[0, 1]^2`. Its `Bu x Bv = (1 + uv) * q` with `q = (-v, -u, 1 + 3uv)`, so on the
    /// positive domain the unit normal is `q / sqrt(L)` and both `Buuv x Buv` and
    /// `Buvv x Buv` are non-zero (a torus alone cannot reach the `Cuvv` coefficient).
    fn biquadratic_base() -> Surface {
        use crate::nurbs::math::{CPoint, NOW};
        let mut net = Vec::new();
        for i in 0..3 {
            let mut row = Vec::new();
            for j in 0..3 {
                let fi = f64::from(i) / 2.0;
                let fj = f64::from(j) / 2.0;
                let x = fi + if i == 2 { fj } else { 0.0 };
                let y = fj + if j == 2 { fi } else { 0.0 };
                row.push(CPoint::new(x, y, fi * fj, NOW));
            }
            net.push(row);
        }
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        Surface::from(BSplineSurface::from_data(2, 2, 2, 2, 5, 5, &net, &knots, &knots).unwrap())
    }

    /// The closed-form derivatives of `B + d * (q / sqrt(L))`, derived independently of
    /// the kernel's cross-product/quotient recurrence.
    #[derive(Clone, Copy)]
    struct ClosedForm {
        s: Vec3,
        su: Vec3,
        sv: Vec3,
        suu: Vec3,
        suv: Vec3,
        svv: Vec3,
        suuu: Vec3,
        suuv: Vec3,
        suvv: Vec3,
        svvv: Vec3,
    }

    fn closed_form(u: f64, v: f64, d: f64) -> ClosedForm {
        let q = Vec3::new(-v, -u, 1.0 + 3.0 * u * v);
        let qu = Vec3::new(0.0, -1.0, 3.0 * v);
        let qv = Vec3::new(-1.0, 0.0, 3.0 * u);
        let quv = Vec3::new(0.0, 0.0, 3.0);
        let l = 1.0 + u * u + v * v + 6.0 * u * v + 9.0 * u * u * v * v;
        let lu = 2.0 * u + 6.0 * v + 18.0 * u * v * v;
        let lv = 2.0 * v + 6.0 * u + 18.0 * u * u * v;
        let luu = 2.0 + 18.0 * v * v;
        let lvv = 2.0 + 18.0 * u * u;
        let luv = 6.0 + 36.0 * u * v;
        let luuv = 36.0 * v;
        let luvv = 36.0 * u;
        let w = det::powf(l, -0.5);
        let a = -0.5 * det::powf(l, -1.5);
        let b = 0.75 * det::powf(l, -2.5);
        let c = -1.875 * det::powf(l, -3.5);
        let w_u = a * lu;
        let w_v = a * lv;
        let w_uu = b * lu * lu + a * luu;
        let w_uv = b * lu * lv + a * luv;
        let w_vv = b * lv * lv + a * lvv;
        let w_uuu = c * lu * lu * lu + 3.0 * b * lu * luu;
        let w_uuv = c * lu * lu * lv + b * (2.0 * lu * luv + lv * luu) + a * luuv;
        let w_uvv = c * lu * lv * lv + b * (lu * lvv + 2.0 * lv * luv) + a * luvv;
        let w_vvv = c * lv * lv * lv + 3.0 * b * lv * lvv;

        let n = q * w;
        let n_u = qu * w + q * w_u;
        let n_v = qv * w + q * w_v;
        let n_uu = 2.0 * (qu * w_u) + q * w_uu;
        let n_uv = quv * w + qu * w_v + qv * w_u + q * w_uv;
        let n_vv = 2.0 * (qv * w_v) + q * w_vv;
        let n_uuu = q * w_uuu + 3.0 * (qu * w_uu);
        let n_uuv = q * w_uuv + 2.0 * (qu * w_uv) + qv * w_uu + 2.0 * (quv * w_u);
        let n_uvv = q * w_uvv + qu * w_vv + 2.0 * (qv * w_uv) + 2.0 * (quv * w_v);
        let n_vvv = q * w_vvv + 3.0 * (qv * w_vv);

        let b0 = Vec3::new(u + u * u * v, v + u * v * v, u * v);
        let bu = Vec3::new(1.0 + 2.0 * u * v, v * v, v);
        let bv = Vec3::new(u * u, 1.0 + 2.0 * u * v, u);
        let buu = Vec3::new(2.0 * v, 0.0, 0.0);
        let buv = Vec3::new(2.0 * u, 2.0 * v, 1.0);
        let buvv = Vec3::new(0.0, 2.0, 0.0);
        let bvv = Vec3::new(0.0, 2.0 * u, 0.0);
        let buuv = Vec3::new(2.0, 0.0, 0.0);
        let buuu = Vec3::ZERO;
        let bvvv = Vec3::ZERO;

        ClosedForm {
            s: b0 + d * n,
            su: bu + d * n_u,
            sv: bv + d * n_v,
            suu: buu + d * n_uu,
            suv: buv + d * n_uv,
            svv: bvv + d * n_vv,
            suuu: buuu + d * n_uuu,
            suuv: buuv + d * n_uuv,
            suvv: buvv + d * n_uvv,
            svvv: bvvv + d * n_vvv,
        }
    }

    fn assert_component_close(got: Vec3, want: Vec3, tol: f64, what: &str) {
        for (axis, g, w) in [
            ("x", got.x, want.x),
            ("y", got.y, want.y),
            ("z", got.z, want.z),
        ] {
            let scale = g.abs().max(w.abs());
            assert!(
                (g - w).abs() <= tol * scale,
                "{what}.{axis}: got {g:?}, want {w:?}"
            );
        }
    }

    fn offset_evaluates(d: f64) -> (Kernel, OffsetSurface) {
        let k = Kernel::default();
        let off = OffsetSurface::new(&k, d, biquadratic_base(), true, SS_UNKNOWN).unwrap();
        (k, off)
    }

    #[test]
    fn biquadratic_base_matches_its_closed_form() {
        let k = &Kernel::default();
        let base = biquadratic_base();
        for (u, v) in [(0.25, 0.5), (0.5, 0.25)] {
            let m = base
                .evaluate(k, Point2::new(u, v), 2, 2, flags(true, false))
                .unwrap();
            let cf = closed_form(u, v, 0.0);
            assert_component_close(m[0][0], cf.s, 1e-12, "B");
            assert_component_close(m[1][0], cf.su, 1e-12, "Bu");
            assert_component_close(m[0][1], cf.sv, 1e-12, "Bv");
            assert_component_close(m[2][0], cf.suu, 1e-12, "Buu");
            assert_component_close(m[1][1], cf.suv, 1e-12, "Buv");
            assert_component_close(m[0][2], cf.svv, 1e-12, "Bvv");
        }
    }

    #[test]
    fn offset_third_derivatives_match_closed_form_by_default() {
        // The public bound permits total order 3: equal highest orders with
        // `only_upper_half = true` fill the i + j <= 3 entries of the 4x4 matrix.
        // A full rectangular (3, 3) request exceeds MAX_DERIVS and is not this test.
        for d in [0.125, -0.125] {
            for (u, v) in [(0.25, 0.5), (0.5, 0.25)] {
                let (k, off) = offset_evaluates(d);
                let m = off
                    .evaluate(&k, Point2::new(u, v), 3, 3, flags(true, true))
                    .unwrap();
                let cf = closed_form(u, v, d);
                assert_component_close(m[0][0], cf.s, 1e-10, "S");
                assert_component_close(m[1][0], cf.su, 1e-10, "Su");
                assert_component_close(m[0][1], cf.sv, 1e-10, "Sv");
                assert_component_close(m[2][0], cf.suu, 1e-10, "Suu");
                assert_component_close(m[1][1], cf.suv, 1e-10, "Suv");
                assert_component_close(m[0][2], cf.svv, 1e-10, "Svv");
                assert_component_close(m[3][0], cf.suuu, 1e-10, "Suuu");
                assert_component_close(m[2][1], cf.suuv, 1e-10, "Suuv");
                assert_component_close(m[1][2], cf.suvv, 1e-10, "Suvv");
                assert_component_close(m[0][3], cf.svvv, 1e-10, "Svvv");
            }
        }
    }

    #[test]
    fn offset_unchanged_partials_default_bits() {
        // Sampled pre-fix bits, not a universal bit-identity proof.
        let expected: [[[u64; 3]; 7]; 4] = [
            [
                [
                    4597784033420957231,
                    4603052133372172998,
                    4597843606503600894,
                ],
                [
                    4608507369001728780,
                    4595937248662427790,
                    4602721857074240154,
                ],
                [
                    4575355825046357480,
                    4608374220493674685,
                    4597551169972174395,
                ],
                [
                    4606488318174322130,
                    4594149428474944805,
                    13811210086974777617,
                ],
                [
                    4603548734204850756,
                    4607464454410458233,
                    4607524890612695553,
                ],
                [
                    4590854552892320701,
                    4602398157112256935,
                    13790382657961158572,
                ],
                [
                    4594342907449483204,
                    13824079142491288122,
                    4599049961336867727,
                ],
            ],
            [
                [
                    4603052133372172998,
                    4597784033420957231,
                    4597843606503600894,
                ],
                [
                    4608374220493674685,
                    4575355825046357480,
                    4597551169972174395,
                ],
                [
                    4595937248662427790,
                    4608507369001728780,
                    4602721857074240154,
                ],
                [
                    4602398157112256935,
                    4590854552892320701,
                    13790382657961158572,
                ],
                [
                    4607464454410458233,
                    4603548734204850756,
                    4607524890612695553,
                ],
                [
                    4594149428474944805,
                    4606488318174322130,
                    13811210086974777617,
                ],
                [
                    4578434541086050647,
                    13818365831681546033,
                    4589762622815018533,
                ],
            ],
            [
                [
                    4599496712514278632,
                    4603431404879963450,
                    4576459430447861784,
                ],
                [
                    4608109268411991284,
                    4599294204986700729,
                    4602592743369460427,
                ],
                [
                    4593127507237113762,
                    4608242416920045379,
                    4598487244331827426,
                ],
                [
                    4607529469112865047,
                    13817521465329720613,
                    4587838050120001809,
                ],
                [
                    4600938989108239225,
                    4606618347579135758,
                    4606497475174661117,
                ],
                [
                    13814226589747096509,
                    4602819150202841901,
                    4567010621106382764,
                ],
                [
                    13817714944304259012,
                    4600707105636512314,
                    13822421998191643535,
                ],
            ],
            [
                [
                    4603431404879963450,
                    4599496712514278632,
                    4576459430447861784,
                ],
                [
                    4608242416920045379,
                    4593127507237113762,
                    4598487244331827426,
                ],
                [
                    4599294204986700729,
                    4608109268411991284,
                    4602592743369460427,
                ],
                [
                    4602819150202841901,
                    13814226589747096509,
                    4567010621106382764,
                ],
                [
                    4606618347579135758,
                    4600938989108239224,
                    4606497475174661117,
                ],
                [
                    13817521465329720613,
                    4607529469112865047,
                    4587838050120001809,
                ],
                [
                    13801806577940826455,
                    4594993794826770225,
                    13813134659669794341,
                ],
            ],
        ];
        let mut sample = 0;
        for d in [0.125, -0.125] {
            for (u, v) in [(0.25, 0.5), (0.5, 0.25)] {
                let (k, off) = offset_evaluates(d);
                let m = off
                    .evaluate(&k, Point2::new(u, v), 3, 3, flags(true, true))
                    .unwrap();
                for (n, (i, j)) in [(0, 0), (1, 0), (0, 1), (2, 0), (1, 1), (0, 2), (3, 0)]
                    .into_iter()
                    .enumerate()
                {
                    let p = m[i][j];
                    assert_eq!(
                        [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()],
                        expected[sample][n],
                        "sample {sample}, D[{i}][{j}]"
                    );
                }
                sample += 1;
            }
        }
    }

    /// The B-spline base of the `extension_sequence` fixture (WR-164): degree 3 x 3,
    /// a 5 x 5 net of non-rational (`NOW`) control points and knots
    /// `[0,0,0,0,.5,1,1,1,1]`, built through the public `from_data`.
    fn wr_164_base() -> Surface {
        use crate::nurbs::math::{CPoint, NOW};
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.11682550269259515, NOW),
                CPoint::new(0.0, 0.375, 0.10643255794977993, NOW),
                CPoint::new(0.0, 0.75, 0.0771028627866534, NOW),
                CPoint::new(0.0, 1.125, 0.034054830890782935, NOW),
                CPoint::new(0.0, 1.5, -0.015052322815247873, NOW),
            ],
            vec![
                CPoint::new(0.5, 0.0, 0.23958622895964427, NOW),
                CPoint::new(0.5, 0.375, 0.21827233446462932, NOW),
                CPoint::new(0.5, 0.75, 0.15812287309950565, NOW),
                CPoint::new(0.5, 1.125, 0.06983978945462085, NOW),
                CPoint::new(0.5, 1.5, -0.030869366510477145, NOW),
            ],
            vec![
                CPoint::new(1.0, 0.0, 0.29781389731127655, NOW),
                CPoint::new(1.0, 0.375, 0.2713199956625681, NOW),
                CPoint::new(1.0, 0.75, 0.19655215283576333, NOW),
                CPoint::new(1.0, 1.125, 0.08681325289519475, NOW),
                CPoint::new(1.0, 1.5, -0.03837168099325073, NOW),
            ],
            vec![
                CPoint::new(1.5, 0.0, 0.2758247620233231, NOW),
                CPoint::new(1.5, 0.375, 0.2512870417110762, NOW),
                CPoint::new(1.5, 0.75, 0.18203969415312937, NOW),
                CPoint::new(1.5, 1.125, 0.08040338290613742, NOW),
                CPoint::new(1.5, 1.5, -0.035538501977078495, NOW),
            ],
            vec![
                CPoint::new(2.0, 0.0, 0.17954164323118696, NOW),
                CPoint::new(2.0, 0.375, 0.16356939116182573, NOW),
                CPoint::new(2.0, 0.75, 0.11849445851707789, NOW),
                CPoint::new(2.0, 1.125, 0.05233669153712017, NOW),
                CPoint::new(2.0, 1.5, -0.023132952227109788, NOW),
            ],
        ];
        let knots = [0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        Surface::from(BSplineSurface::from_data(4, 4, 3, 3, 8, 8, &net, &knots, &knots).unwrap())
    }

    fn wr_164_offset(k: &Kernel, d: f64) -> OffsetSurface {
        let mut o =
            OffsetSurface::new(k, d, wr_164_base(), true, crate::geom::extent2d::SS_NONE).unwrap();
        o.set_allow_extension(true);
        o
    }

    /// The fixture's public out-of-domain point evaluations; they make the B-spline
    /// extension upstream stores in `m_pExtendedSurface` (no private injection).
    fn wr_164_extend(o: &OffsetSurface, k: &Kernel) {
        for uv in [
            Point2::new(1.4, 0.5),
            Point2::new(2.6, 0.5),
            Point2::new(1.2, 0.3),
        ] {
            o.evaluate_point(k, uv).unwrap();
        }
        assert!(
            o.with_extended_base_surface(|e| e.is_some()),
            "the public evaluations made an extension"
        );
    }

    /// Pure relative 1e-9 agreement (no absolute floor; two exact zeros agree).
    fn same_point(a: Point3, b: Point3) -> bool {
        [(a.x, b.x), (a.y, b.y), (a.z, b.z)]
            .iter()
            .all(|(x, y)| (x - y).abs() <= 1e-9 * x.abs().max(y.abs()))
    }

    fn assert_same_point(a: Point3, b: Point3, ctx: &str) {
        assert!(same_point(a, b), "{ctx}: {a:?} vs {b:?}");
    }

    /// WR-164: with a stored extension, upstream's `SwapUV` negates the distance for the
    /// extension and again for the base, leaving the distance and putting the offset on
    /// the other side. The base's swap keeps the extension's one negation, so
    /// `Offset(uv)` after the swap is the pre-swap `Offset(vu)`, and a second swap
    /// restores the distance and the evaluations. Measured here: the distance, the
    /// stored extension's presence and public point evaluations at asymmetric
    /// inside-domain parameters, for both signs of the distance.
    #[test]
    fn wr_164_swap_uv_with_an_extension_negates_once() {
        const POINTS: [Point2; 3] = [
            Point2::new(0.2, 0.7),
            Point2::new(0.8, 0.15),
            Point2::new(0.35, 0.55),
        ];
        let before_and_swapped = |off: &OffsetSurface, k: &Kernel| {
            let before: Vec<Point3> = POINTS
                .iter()
                .map(|&uv| off.evaluate_point(k, uv).unwrap())
                .collect();
            let swapped: Vec<Point3> = POINTS
                .iter()
                .map(|&uv| off.evaluate_point(k, Point2::new(uv.y, uv.x)).unwrap())
                .collect();
            (before, swapped)
        };

        for d in [0.4, -0.3] {
            // One negation: the swapped offset is the pre-swap one with its parameters
            // exchanged, and a second swap restores both.
            let k = Kernel::default();
            let mut off = wr_164_offset(&k, d);
            wr_164_extend(&off, &k);
            let (before, before_swapped) = before_and_swapped(&off, &k);
            off.swap_uv(&k).unwrap();
            assert_eq!(off.offset_distance(), -d, "d {d} is negated once");
            assert!(off.extended_base_surface().is_some());
            for (i, &uv) in POINTS.iter().enumerate() {
                assert_same_point(
                    off.evaluate_point(&k, uv).unwrap(),
                    before_swapped[i],
                    "the swap maps uv to vu",
                );
            }
            off.swap_uv(&k).unwrap();
            assert_eq!(off.offset_distance(), d, "double swap restores d {d}");
            for (i, &uv) in POINTS.iter().enumerate() {
                assert_same_point(
                    off.evaluate_point(&k, uv).unwrap(),
                    before[i],
                    "double swap restores the evaluations",
                );
            }
        }
    }

    /// WR-164 control: an owned offset with no extension negates once, as upstream.
    #[test]
    fn wr_164_swap_uv_without_an_extension_negates_once() {
        let k = Kernel::default();
        let mut off = wr_164_offset(&k, 0.4);
        assert!(off.extended_base_surface().is_none());
        off.swap_uv(&k).unwrap();
        assert_eq!(off.offset_distance(), -0.4);
        assert!(off.extended_base_surface().is_none());
    }

    /// WR-164 partial state: a non-owned offset still swaps (and negates for) its
    /// extension before refusing the base with `SM_ERR`; the fix does not hide that
    /// error or the one negation already made. Measured: the error's operation, the
    /// distance and the stored extension, not the whole edit.
    #[test]
    fn wr_164_swap_uv_non_owned_keeps_the_extension_negation_and_error() {
        let k = Kernel::default();
        let mut off = OffsetSurface::new(&k, 0.4, wr_164_base(), false, SS_UNKNOWN).unwrap();
        off.set_allow_extension(true);
        wr_164_extend(&off, &k);
        let err = off.swap_uv(&k).unwrap_err();
        assert_eq!(err.operation(), OP_EDIT);
        assert_eq!(err.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(
            err.surface_failure(),
            Some(&SurfaceFailure::BaseSurfaceNotOwned)
        );
        assert_eq!(off.offset_distance(), -0.4);
        assert!(off.extended_base_surface().is_some());
    }

    /// WR-164 failure precedence: the extension is swapped and negated, then the base's
    /// edit notification fails before the base is swapped, so the second negation does
    /// not run. Measured: the notification order, the propagated error operation, the
    /// distance, the stored extension and an unchanged base point.
    #[test]
    fn wr_164_swap_uv_failed_base_edit_keeps_the_extension_negation() {
        use crate::geom::object::NotifyOperation;
        let k = Kernel::default();
        let mut off = wr_164_offset(&k, 0.4);
        wr_164_extend(&off, &k);
        let base_point = off
            .base_surface()
            .evaluate_point(&k, Point2::new(0.3, 0.7))
            .unwrap();
        let mut events = Vec::new();
        let err = off
            .swap_uv_notifying(&k, &mut |_, _, op| {
                events.push(op);
                if events.len() == 3 {
                    return Err(SolidError::sm_err("test::wr164::notify"));
                }
                Ok(())
            })
            .unwrap_err();
        assert_eq!(err.operation(), "test::wr164::notify");
        assert_eq!(err, SolidError::sm_err("test::wr164::notify"));
        assert_eq!(
            events,
            [
                NotifyOperation::PreEdit,
                NotifyOperation::PostEdit,
                NotifyOperation::PreEdit
            ]
        );
        assert_eq!(off.offset_distance(), -0.4);
        assert!(off.extended_base_surface().is_some());
        let base_after = off
            .base_surface()
            .evaluate_point(&k, Point2::new(0.3, 0.7))
            .unwrap();
        assert_same_point(base_after, base_point, "the base was not swapped");
    }

    /// The farthest an offset (4) of a half cylinder (r 5, its axis the z axis) evaluated
    /// from 0.07 to 3 domains of turn past both ends of its arc lies from 9 off its axis
    /// (WR-633, the fork's tangency-labs/smlib@de0a6b8).
    fn as_itself_off_circle() -> f64 {
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let mut half = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            5.0,
            0.0,
            180.0,
            10.0,
            false,
            false,
            false,
        );
        half.make_nurb(&k).unwrap();
        let half = Surface::from(half);
        let d = half.natural_uv_domain_with_nurb(&k).unwrap();
        let len = d.max().x - d.min().x;
        let v = 0.5 * (d.min().y + d.max().y);
        let mut worst: f64 = 0.0;
        for f in [0.07, 0.25, 0.5, 1.0, 2.0, 3.0] {
            let mut o =
                OffsetSurface::new(&k, 4.0, half.clone(), true, crate::geom::extent2d::SS_NONE)
                    .unwrap();
            o.set_allow_extension(true);
            for u in [d.max().x + f * len, d.min().x - f * len] {
                let p = o.evaluate_point_extending(&k, Point2::new(u, v)).unwrap();
                let r = (p.x * p.x + p.y * p.y).sqrt();
                worst = worst.max((r - 9.0).abs());
            }
        }
        worst
    }

    #[test]
    fn wr633_offset_of_a_cylinder_continues_as_itself_past_its_domain() {
        let fixed = as_itself_off_circle();
        assert!(
            fixed < 1e-9,
            "the continuation leaves the circle by {fixed}"
        );
    }

    /// A partial cylinder (r 5, its axis the z axis, from 0 degrees to `end_deg`), its NURB
    /// made, and an offset 4 of it that may extend.
    fn wr650_offset(end_deg: f64) -> (Kernel, Surface, OffsetSurface) {
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let mut arc = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            5.0,
            0.0,
            end_deg,
            10.0,
            false,
            false,
            false,
        );
        arc.make_nurb(&k).unwrap();
        let arc = Surface::from(arc);
        let mut o =
            OffsetSurface::new(&k, 4.0, arc.clone(), true, crate::geom::extent2d::SS_NONE).unwrap();
        o.set_allow_extension(true);
        (k, arc, o)
    }

    /// The angle of `p` about the z axis, in degrees.
    fn wr650_deg(p: Point3) -> f64 {
        det::atan2(p.y, p.x).to_degrees()
    }

    /// The half cylinder r 5 offset 4 of the fork's tangency-labs/smlib@93db777 (WR-650):
    /// its extension keeps the base's spans and joins quarter-turn spans of half a domain
    /// each, so half a domain past its end lies at 270 degrees and a domain past it at 360;
    /// inside its arc the points are the same before and after it is extended.
    fn wr650_half_cylinder() -> (f64, f64, f64) {
        let (k, arc, mut o) = wr650_offset(180.0);
        let d = arc.natural_uv_domain_with_nurb(&k).unwrap();
        let len = d.max().x - d.min().x;
        let v = 0.5 * (d.min().y + d.max().y);
        let inside: Vec<Point2> = [0.0, 0.1, 0.37, 0.5, 0.81, 1.0]
            .iter()
            .map(|f| Point2::new(d.min().x + f * len, v))
            .collect();
        let before: Vec<Point3> = inside
            .iter()
            .map(|&uv| o.evaluate_point_extending(&k, uv).unwrap())
            .collect();
        let half = o
            .evaluate_point_extending(&k, Point2::new(d.max().x + 0.5 * len, v))
            .unwrap();
        let whole = o
            .evaluate_point_extending(&k, Point2::new(d.max().x + len, v))
            .unwrap();
        let mut moved: f64 = 0.0;
        for (uv, b) in inside.iter().zip(&before) {
            moved = moved.max((o.evaluate_point_extending(&k, *uv).unwrap() - *b).length());
        }
        // 270 deg is -90 from atan2; 360 deg is 0
        (
            (wr650_deg(half) + 90.0).abs(),
            wr650_deg(whole).abs(),
            moved,
        )
    }

    #[test]
    fn wr650_half_cylinder_extension_continues_in_quarter_turns() {
        let (half, whole, moved) = wr650_half_cylinder();
        assert!(
            half < 1e-9,
            "half a domain past the end is {half} deg off 270"
        );
        assert!(whole < 1e-9, "a domain past the end is {whole} deg off 360");
        assert!(
            moved < 1e-12,
            "inside the arc the extension moved a point {moved}"
        );
    }

    /// The 294 deg partial cylinder r 5 offset 4 of the fork's tangency-labs/smlib@b298cc2
    /// (WR-650), evaluated from 4.5 to 900 degrees (of the base's parameter per degree)
    /// past either end: the farthest off radius 9 and off the same point a turn back, the
    /// extension's reach round the axis less the turn's, the farthest the closure (the
    /// extension's ends) lies from -33 degrees, and the farthest a point inside the arc
    /// moved once extended.
    fn wr650_partial_cylinder() -> [f64; 5] {
        let (k, arc, mut o) = wr650_offset(294.0);
        let d = arc.natural_uv_domain_with_nurb(&k).unwrap();
        let len = d.max().x - d.min().x;
        let per_deg = len / 294.0;
        let turn = 360.0 * per_deg;
        let v = 0.5 * (d.min().y + d.max().y);
        let inside: Vec<Point2> = [0.0, 0.2, 0.5, 0.77, 1.0]
            .iter()
            .map(|f| Point2::new(d.min().x + f * len, v))
            .collect();
        let before: Vec<Point3> = inside
            .iter()
            .map(|&uv| o.evaluate_point_extending(&k, uv).unwrap())
            .collect();
        let (mut off_radius, mut off_turn): (f64, f64) = (0.0, 0.0);
        for deg in [4.5, 18.0, 45.0, 100.0, 300.0, 500.0, 900.0] {
            for (u, back) in [
                (d.max().x + deg * per_deg, -turn),
                (d.min().x - deg * per_deg, turn),
            ] {
                let p = o.evaluate_point_extending(&k, Point2::new(u, v)).unwrap();
                let q = o
                    .evaluate_point_extending(&k, Point2::new(u + back, v))
                    .unwrap();
                off_radius = off_radius.max(((p.x * p.x + p.y * p.y).sqrt() - 9.0).abs());
                off_turn = off_turn.max((p - q).length());
            }
        }
        let e = o.extended_base_surface().unwrap();
        let ed = e.natural_uv_domain_with_nurb(&k).unwrap();
        let reach = ((ed.max().x - ed.min().x) - turn).abs();
        let mut closure: f64 = 0.0;
        for u in [ed.min().x, ed.max().x] {
            let p = o.evaluate_point_extending(&k, Point2::new(u, v)).unwrap();
            closure = closure.max((wr650_deg(p) + 33.0).abs());
        }
        let mut moved: f64 = 0.0;
        for (uv, b) in inside.iter().zip(&before) {
            moved = moved.max((o.evaluate_point_extending(&k, *uv).unwrap() - *b).length());
        }
        [off_radius, off_turn, reach / turn, closure, moved]
    }

    #[test]
    fn wr650_partial_cylinder_extension_closes_its_turn() {
        let [off_radius, off_turn, reach, closure, moved] = wr650_partial_cylinder();
        assert!(off_radius < 1e-9, "{off_radius} off radius 9");
        assert!(off_turn < 1e-9, "{off_turn} off the point a turn back");
        assert!(
            reach < 1e-12,
            "the extension reaches {reach} turns past one turn"
        );
        assert!(closure < 1e-9, "the closure lies {closure} deg off -33");
        assert!(
            moved < 1e-12,
            "inside the arc the extension moved a point {moved}"
        );
    }

    /// The farthest an offset `d` of `base` evaluated 0.3 and 0.6 domains past each side
    /// (and past both sides at once) lies off the surface `off` measures (WR-650: a
    /// sphere's or torus's generator continues as a circle).
    fn wr650_off_surface(base: Surface, d: f64, off: impl Fn(Point3) -> f64) -> f64 {
        let k = Kernel::default();
        let dom = base.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi, size) = (dom.min(), dom.max(), dom.size());
        let mut o = OffsetSurface::new(&k, d, base, true, crate::geom::extent2d::SS_NONE).unwrap();
        o.set_allow_extension(true);
        let mid = dom.mid();
        let mut worst: f64 = 0.0;
        for f in [0.3, 0.6] {
            let (du, dv) = (f * size.x, f * size.y);
            for uv in [
                Point2::new(hi.x + du, mid.y),
                Point2::new(lo.x - du, mid.y),
                Point2::new(mid.x, hi.y + dv),
                Point2::new(mid.x, lo.y - dv),
                Point2::new(hi.x + du, hi.y + dv),
                Point2::new(lo.x - du, lo.y - dv),
            ] {
                let p = o.evaluate_point_extending(&k, uv).unwrap();
                assert!(off(p).is_finite(), "{p:?} at {uv:?}");
                worst = worst.max(off(p).abs());
            }
        }
        worst
    }

    #[test]
    fn wr650_sphere_and_torus_generators_continue_as_circles() {
        use crate::surface::sphere::{Sphere, SphereOptions};
        use crate::surface::torus::{Torus, TorusOptions};
        let k = Kernel::default();
        let torus = Torus::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, -60.0, 200.0, 60.0),
            10.0,
            3.0,
            TorusOptions::default(),
        )
        .unwrap();
        let off = wr650_off_surface(Surface::from(torus), 1.0, |p| {
            let r = (p.x * p.x + p.y * p.y).sqrt() - 10.0;
            (r * r + p.z * p.z).sqrt() - 4.0
        });
        assert!(
            off < 1e-9,
            "the torus's extension is {off} off the tube r 4"
        );
        let sphere = Sphere::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, -30.0, 120.0, 40.0),
            5.0,
            SphereOptions::default(),
        )
        .unwrap();
        let off = wr650_off_surface(Surface::from(sphere), 2.0, |p| p.length() - 7.0);
        assert!(off < 1e-9, "the sphere's extension is {off} off radius 7");
    }

    /// A plain surface of revolution (not a torus) of a semicircle r 2 about (10, 0, 0) in
    /// the x/z plane, two rational quadratic quarter arcs, revolved a quarter turn about z:
    /// the concave round of a circular edge SMLib builds is such a surface.
    fn revolved_semicircle() -> Surface {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;
        use crate::surface::surf_of_revolution::SurfOfRevolution;
        let k = Kernel::default();
        let h = core::f64::consts::FRAC_1_SQRT_2;
        let cp = |x: f64, z: f64, w: f64| CPoint::new(x * w, 0.0, z * w, w);
        let pts = vec![
            cp(10.0, -2.0, 1.0),
            cp(12.0, -2.0, h),
            cp(12.0, 0.0, 1.0),
            cp(12.0, 2.0, h),
            cp(10.0, 2.0, 1.0),
        ];
        let arc = NlCurve::new(pts, 2, vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0]).unwrap();
        let gen = Curve::from(BSplineCurve::from_nurb(arc, 3, false));
        let d = Extent2d::from_bounds(0.0, 0.0, 90.0, 1.0);
        let mut rev =
            SurfOfRevolution::new(&k, gen, Vec3::ZERO, Vec3::X, Vec3::Y, d, false).unwrap();
        rev.make_nurb(&k).unwrap();
        Surface::from(rev)
    }

    /// #21288 (review): a horn torus's tube only touches its axis, so its offset's
    /// extension does not stop there (a stop is where the generator circle crosses the
    /// axis); the offset 1 of the torus R 4 r 4 past it is its point 1 out along the
    /// tube's radius, as for a tube a hair clear of the axis.
    #[test]
    fn horn_torus_offset_extension_carries_on_past_its_touch() {
        use crate::surface::torus::{Torus, TorusOptions};
        let k = Kernel::default();
        let torus = Torus::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, -60.0, 200.0, 60.0),
            4.0,
            4.0,
            TorusOptions::default(),
        )
        .unwrap();
        let base = Surface::from(torus);
        let dom = base.natural_uv_domain_with_nurb(&k).unwrap();
        for f in [0.3, 0.6, 0.8, 1.0, 1.5] {
            let mut o =
                OffsetSurface::new(&k, 1.0, base.clone(), true, crate::geom::extent2d::SS_NONE)
                    .unwrap();
            o.set_allow_extension(true);
            let uv = Point2::new(dom.mid().x, dom.max().y + f * dom.size().y);
            let p = o.evaluate_point_extending(&k, uv).unwrap();
            // the base point on its tube, and the offset 1 along the tube's outward
            // radius there (past the axis, near the touch)
            let q = o
                .extended_base_surface()
                .unwrap()
                .evaluate_point(&k, uv)
                .unwrap();
            let m = Vec3::new(q.x, q.y, 0.0);
            let radius = q - (Point3::new(0.0, 0.0, 0.0) + m * (4.0 / m.length()));
            assert!(
                (radius.length() - 4.0).abs() < 1e-9 * 4.0,
                "f {f}: {q:?} off the tube"
            );
            let want = q + radius * (1.0 / radius.length());
            assert!(p.distance(want) < 1e-9 * 5.0, "f {f}: {p:?}, not {want:?}");
            let ed = o
                .extended_base_surface()
                .unwrap()
                .natural_uv_domain_with_nurb(&k)
                .unwrap();
            assert!(
                ed.max().y >= uv.y,
                "f {f}: the extension stops at {} short of {}",
                ed.max().y,
                uv.y
            );
        }
    }

    /// #21288 (review): the offset 2 of the sphere r 5 between latitudes -30 and 40 is the
    /// sphere r 7 however far past its generator's ends it is evaluated. Its extension
    /// stops at the poles (and the points past them are taken at the pole): carried on
    /// through a pole the generator circle comes back down the far meridian, the surface's
    /// normal reversed, and the offset there lay inside at r 3 (0.9 domains and more past
    /// latitude 40, the pole 50 deg on).
    #[test]
    fn sphere_offset_extension_stops_at_its_poles() {
        use crate::surface::sphere::{Sphere, SphereOptions};
        let k = Kernel::default();
        let sphere = Sphere::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, -30.0, 120.0, 40.0),
            5.0,
            SphereOptions::default(),
        )
        .unwrap();
        let base = Surface::from(sphere);
        let dom = base.natural_uv_domain_with_nurb(&k).unwrap();
        for high in [false, true] {
            for f in [0.3, 0.6, 0.9, 1.0, 1.2, 1.5, 4.0] {
                let mut o =
                    OffsetSurface::new(&k, 2.0, base.clone(), true, crate::geom::extent2d::SS_NONE)
                        .unwrap();
                o.set_allow_extension(true);
                let v = if high {
                    dom.max().y + f * dom.size().y
                } else {
                    dom.min().y - f * dom.size().y
                };
                let p = o
                    .evaluate_point_extending(&k, Point2::new(dom.mid().x, v))
                    .unwrap();
                assert!(
                    (p.length() - 7.0).abs() < 1e-9 * 7.0,
                    "high {high} f {f}: the offset point {p:?} lies at r {}",
                    p.length()
                );
                // and its normal points out of the sphere, there and just short of it
                let out = p * (1.0 / p.length());
                for side in [Side::Left, Side::Right] {
                    let n = o
                        .evaluate_normal_extending(&k, Point2::new(dom.mid().x, v), side, side)
                        .unwrap();
                    assert!(
                        (n - out).length() < 1e-9,
                        "high {high} f {f} {side:?}: the normal {n:?} at {p:?}"
                    );
                }
                // the extension ends at the pole: its end is on the axis, r 5
                let ext = o.extended_base_surface().unwrap();
                let ed = ext.natural_uv_domain_with_nurb(&k).unwrap();
                let end = if high { ed.max().y } else { ed.min().y };
                let q = ext
                    .evaluate_point(&k, Point2::new(dom.mid().x, end))
                    .unwrap();
                if f >= 0.9 {
                    let pole = if high { 5.0 } else { -5.0 };
                    assert!(
                        q.distance(Point3::new(0.0, 0.0, pole)) < 1e-9 * 5.0,
                        "high {high} f {f}: the extension ends at {q:?}, not the pole"
                    );
                    let inward = if high { -1.0 } else { 1.0 };
                    for dv in [0.0, 1e-9, 1e-6] {
                        let uv = Point2::new(dom.mid().x, end + inward * dv);
                        let n = o.evaluate_normal(&k, uv, Side::Left, Side::Left).unwrap();
                        let p = o.evaluate_point(&k, uv).unwrap();
                        assert!(
                            (n - p * (1.0 / p.length())).length() < 1e-6,
                            "high {high} f {f} dv {dv}: the normal {n:?} at {p:?}"
                        );
                    }
                }
            }
        }
    }

    /// #21288 (review): an 80 deg partial cylinder evaluated 180 deg on closes its turn
    /// exactly (360 deg, the turn's closure), the point on its offset. Its
    /// spans (70 deg, two closing either side) reach 2 below and 3 above for the asked
    /// -80 to 240 deg, which is short of a turn: decided on the asked interval the
    /// extension did not close and covered -140 to 290 deg, 430 deg, part of it twice.
    #[test]
    fn partial_turn_closes_on_the_spans_it_takes() {
        let (k, arc, mut o) = wr650_offset(80.0);
        let d = arc.natural_uv_domain_with_nurb(&k).unwrap();
        let per_deg = (d.max().x - d.min().x) / 80.0;
        let v = 0.5 * (d.min().y + d.max().y);
        let p = o
            .evaluate_point_extending(&k, Point2::new(d.min().x + 180.0 * per_deg, v))
            .unwrap();
        let ed = o
            .extended_base_surface()
            .unwrap()
            .natural_uv_domain_with_nurb(&k)
            .unwrap();
        let width = (ed.max().x - ed.min().x) / per_deg;
        assert!(
            (width - 360.0).abs() < 1e-9 * 360.0,
            "the extension is {width} deg wide"
        );
        let lo = (ed.min().x - d.min().x) / per_deg;
        assert!(
            (lo + 140.0).abs() < 1e-9 * 140.0,
            "the closure starts at {lo} deg"
        );
        // in the closure's last span above, 150 to 220 deg (its rational arc is not
        // uniform in angle, so the parameter of 180 deg lies near, not at, 180 deg)
        let deg = wr650_deg(p).rem_euclid(360.0);
        assert!(150.0 < deg && deg < 220.0, "the point lies at {deg} deg");
        assert!(
            (det::hypot(p.x, p.y) - 9.0).abs() < 1e-9 * 9.0,
            "{p:?} off r 9"
        );
    }

    /// The fork's tangency-labs/smlib@43fd6b6 (WR-633): a surface of revolution whose
    /// generator is a circle continues it as its own circle, so the offset 0.5 of the
    /// revolved semicircle r 2 stays on its tube r 2.5 past every end.
    #[test]
    fn wr633_43fd6b6_revolved_circle_continues_as_its_circle() {
        let tube = |p: Point3| {
            let r = (p.x * p.x + p.y * p.y).sqrt() - 10.0;
            let d = (r * r + p.z * p.z).sqrt();
            // the offset's side of the tube: r 2.5 outward, 1.5 inward
            (d - 2.5).abs().min((d - 1.5).abs())
        };
        let k = Kernel::default();
        let base = revolved_semicircle();
        assert!(matches!(base.kind(), SurfaceKind::SurfOfRevolution(_)));
        assert!(extends_as_itself(&k, &base));
        let fixed = wr650_off_surface(base, 0.5, tube);
        assert!(fixed < 1e-9, "the continuation is {fixed} off the tube");
    }

    /// The offset surface's named causes, met through its routines: each keeps the operation
    /// and the status of the phrase cause it replaced, with the kind its condition is (the
    /// caller's surface or derivative order: `InvalidInput`).
    #[test]
    fn the_offset_surface_causes_keep_their_operation_and_status() {
        use crate::error::surface::SurfaceFailure;
        use crate::error::{ErrorKind, SM_ERR};
        let k = Kernel::default();
        let check = |e: SolidError, op: &str, failure: SurfaceFailure, kind: ErrorKind| {
            assert_eq!(e.operation(), op, "{e:?}");
            assert_eq!(e.sm_status(), Some(SM_ERR), "{e:?}");
            assert_eq!(e.upstream_status(), Some(SM_ERR), "{e:?}");
            assert_eq!(e.kind(), kind, "{e:?}");
            assert!(!e.is_defect(), "{e:?}");
            assert_eq!(e.surface_failure(), Some(&failure), "{e:?}");
        };
        // a B-spline does not continue as itself
        let e = OffsetSurface::continue_as_itself(
            &k,
            &wr_164_base(),
            Point2::new(-1.0, -1.0),
            Point2::new(2.0, 2.0),
        )
        .unwrap_err();
        check(
            e,
            OP_EXTEND,
            SurfaceFailure::DoesNotContinueAsItself,
            ErrorKind::InvalidInput,
        );
        let off = OffsetSurface::new(&k, 0.4, wr_164_base(), true, SS_UNKNOWN).unwrap();
        // past the third derivative the offset does not evaluate
        let e = off
            .evaluate(&k, Point2::new(0.5, 0.5), 4, 0, EvaluateFlags::default())
            .unwrap_err();
        check(
            e,
            OP_EVAL,
            SurfaceFailure::DerivativeOrderTooHigh { max: MAX_DERIVS },
            ErrorKind::InvalidInput,
        );
        // a non-uniform scale
        let mut off = off;
        let e = off
            .transform(
                &k,
                &Axis2Placement::default(),
                Some(Vec3::new(1.0, 2.0, 1.0)),
            )
            .unwrap_err();
        check(
            e,
            OP_EDIT,
            SurfaceFailure::ScaleNotUniform,
            ErrorKind::InvalidInput,
        );
    }

    /// [`OffsetSurface::evaluate_on_sides`] evaluates the base on the sides asked for.
    /// The base is a plane patch that is only `C0` in u across `u = 1` (`x = u` before
    /// it, `x = 1 + 3 (u - 1)` past it; `y = v`), so on that line `Su` is `(1, 0, 0)`
    /// from below and `(3, 0, 0)` from above, and the offset of a plane has its base's
    /// derivatives. (`evaluate` answers from the base's default side for every distance
    /// but zero, as upstream: `(3, 0, 0)` from both sides.)
    #[test]
    fn an_offset_evaluated_on_sides_answers_from_the_side_asked_at_a_c0_knot_of_its_base() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let net: Vec<Vec<CPoint>> = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 2.0, 3.0, 4.0]
            .iter()
            .map(|&x| vec![CPoint::new(x, 0.0, 0.0, NOW), CPoint::new(x, 2.0, 0.0, NOW)])
            .collect();
        let u = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0];
        let v = [0.0, 0.0, 2.0, 2.0];
        let base =
            Surface::from(BSplineSurface::from_data(6, 1, 3, 1, 10, 3, &net, &u, &v).unwrap());
        for distance in [0.0, 0.25, -1e-9] {
            let offset = OffsetSurface::new(
                &k,
                distance,
                base.clone(),
                true,
                crate::geom::extent2d::SS_NONE,
            )
            .unwrap();
            for (u_side, speed) in [(Side::Right, 1.0), (Side::Left, 3.0)] {
                let flags = EvaluateFlags {
                    u_side,
                    v_side: Side::Left,
                    only_upper_half: true,
                    non_zero_tangents: true,
                };
                let d = offset
                    .evaluate_on_sides(&k, Point2::new(1.0, 0.5), 1, 1, flags)
                    .unwrap();
                let (point, du, dv) = (d[0][0], d[1][0], d[0][1]);
                assert!(
                    (du - Vec3::new(speed, 0.0, 0.0)).length() < 1e-12,
                    "offset {distance}, {u_side:?}: {du:?}"
                );
                assert!((dv - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-12, "{dv:?}");
                assert!(
                    (point - Vec3::new(1.0, 0.5, distance)).length() < 1e-12,
                    "offset {distance}: {point:?}"
                );
            }
        }
    }

    /// The offset of a smooth order-1 polar cap (a rational biquadratic cap whose `v = 0` pole row
    /// has non-uniform weights `[1, cos(pi/4), 1]`) evaluates its exact limit point and first
    /// derivatives in `evaluate_simple` and preserves the `SS_V_MIN` pole singularity in
    /// `get_singularities` and `is_singularity`.
    #[test]
    fn an_offset_of_a_smooth_order1_pole_preserves_the_pole_singularity() {
        use crate::geom::extent2d::SS_VMIN;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::surface::offset_surface::SurfParamType;

        let k = Kernel::default();
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let pt = |x: f64, y: f64, z: f64, w: f64| CPoint::new(x * w, y * w, z * w, w);
        // Smooth order-1 3x3 rational biquadratic polar cap: v = 0 collapses to P = (5, 5, 0)
        // with base tangent plane z = 0 (outward normal -z) and upper arc radius r = 2 on z = 5.
        let net = vec![
            vec![
                pt(5.0, 5.0, 0.0, 1.0),
                pt(0.0, 2.0, 0.0, c),
                pt(0.0, 2.0, 5.0, 1.0),
            ],
            vec![
                pt(5.0, 5.0, 0.0, c),
                pt(0.0, 0.0, 0.0, c * c),
                pt(0.0, 0.0, 5.0, c),
            ],
            vec![
                pt(5.0, 5.0, 0.0, 1.0),
                pt(2.0, 0.0, 0.0, c),
                pt(2.0, 0.0, 5.0, 1.0),
            ],
        ];
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let base = Surface::from(
            BSplineSurface::from_data(2, 2, 2, 2, 5, 5, &net, &knots, &knots).unwrap(),
        );
        for d in [-0.5_f64, 0.5_f64] {
            let off =
                Surface::from(OffsetSurface::new(&k, d, base.clone(), true, SS_UNKNOWN).unwrap());
            let sing = off.get_singularities(&k, true, false).unwrap();
            assert_eq!(sing.singular & SS_VMIN, SS_VMIN, "d={d}: {sing:?}");
            let pole_uv = Point2::new(0.5, 0.0);
            let is_s = off.is_singularity(&k, pole_uv, 1e-6, false).unwrap();
            assert!(
                is_s.singular && is_s.direction == SurfParamType::U,
                "d={d}: pole not flagged by is_singularity: {is_s:?}"
            );
            let flags = EvaluateFlags {
                only_upper_half: true,
                ..EvaluateFlags::default()
            };
            let ev = off.evaluate_simple(&k, pole_uv, 1, 1, flags).unwrap();
            // Limit point is (5, 5, -d) (normal is -z), O_u vanishes, and O_v agrees with
            // a finite difference along v.
            assert!(
                (ev[0][0] - Vec3::new(5.0, 5.0, -d)).length() < 1e-12,
                "d={d}: point {:?}",
                ev[0][0]
            );
            assert!(ev[1][0].length() < 1e-12, "d={d}: O_u {:?}", ev[1][0]);
            let h = 1e-6;
            let p_step = off
                .evaluate_simple(&k, Point2::new(0.5, h), 0, 0, EvaluateFlags::default())
                .unwrap()[0][0];
            let fd_v = (p_step - ev[0][0]) / h;
            assert!(
                (ev[0][1] - fd_v).length() < 1e-4,
                "d={d}: O_v {:?} vs fd {:?}",
                ev[0][1],
                fd_v
            );
        }
    }

    /// #28776: a plain evaluation (`evaluate`, which never returns a vanishing first derivative)
    /// of the offset of a smooth order-1 polar cap gives the exact limit point at every parameter
    /// of the pole row, and the limit derivative across it, as the simple evaluation does. It
    /// extrapolated both from two step-off points before, so the pole row of the offset did not
    /// meet in one point and a face on it could not close its loop there.
    #[test]
    fn a_plain_evaluation_of_an_offset_of_a_smooth_pole_meets_at_its_limit_point() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;

        let k = Kernel::default();
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let pt = |x: f64, y: f64, z: f64, w: f64| CPoint::new(x * w, y * w, z * w, w);
        // the cap of `an_offset_of_a_smooth_order1_pole_preserves_the_pole_singularity`
        let net = vec![
            vec![
                pt(5.0, 5.0, 0.0, 1.0),
                pt(0.0, 2.0, 0.0, c),
                pt(0.0, 2.0, 5.0, 1.0),
            ],
            vec![
                pt(5.0, 5.0, 0.0, c),
                pt(0.0, 0.0, 0.0, c * c),
                pt(0.0, 0.0, 5.0, c),
            ],
            vec![
                pt(5.0, 5.0, 0.0, 1.0),
                pt(2.0, 0.0, 0.0, c),
                pt(2.0, 0.0, 5.0, 1.0),
            ],
        ];
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let base = Surface::from(
            BSplineSurface::from_data(2, 2, 2, 2, 5, 5, &net, &knots, &knots).unwrap(),
        );
        for d in [-0.5_f64, 0.5_f64] {
            let off =
                Surface::from(OffsetSurface::new(&k, d, base.clone(), true, SS_UNKNOWN).unwrap());
            for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let uv = Point2::new(u, 0.0);
                let flags = EvaluateFlags {
                    only_upper_half: true,
                    ..EvaluateFlags::default()
                };
                let plain = off.evaluate(&k, uv, 1, 1, flags).unwrap();
                let simple = off.evaluate_simple(&k, uv, 1, 1, flags).unwrap();
                assert!(
                    (plain[0][0] - Vec3::new(5.0, 5.0, -d)).length() < 1e-12,
                    "d={d}, u={u}: point {:?}",
                    plain[0][0]
                );
                assert!(
                    (plain[0][1] - simple[0][1]).length() < 1e-12,
                    "d={d}, u={u}: O_v {:?} vs the limit {:?}",
                    plain[0][1],
                    simple[0][1]
                );
                assert!(plain[1][0].length() > 0.0, "d={d}, u={u}: O_u vanishes");
            }
        }
    }

    /// Regression test (PR #24407 review): a regular parameter `(u, v) = (0, 3/4)` on
    /// `S(u, v) = (a (1/4 + v) u, 100 (v - 3/4), 0)` with `a = EFF_ZERO` has `|S_u| < tol` and
    /// `S_uu = 0`, yet is regular with normal `+Z` (`S_u x S_v = (0, 0, 100 a)`). `evaluate_simple`
    /// must NOT invoke the pole limit or flip the normal to `-Z`.
    #[test]
    fn regular_small_tangent_point_does_not_trigger_pole_limit() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        let a = EFF_ZERO;
        // Bilinear surface S(u, v) = (a (1/4 + v) u, 100 (v - 3/4), 0) on [0, 1] x [0, 1].
        let p = |u: f64, v: f64| CPoint::new(a * (0.25 + v) * u, 100.0 * (v - 0.75), 0.0, NOW);
        let net = vec![
            vec![p(0.0, 0.0), p(0.0, 1.0)],
            vec![p(1.0, 0.0), p(1.0, 1.0)],
        ];
        let knots = [0.0, 0.0, 1.0, 1.0];
        let base = Surface::from(
            BSplineSurface::from_data(1, 1, 1, 1, 3, 3, &net, &knots, &knots).unwrap(),
        );
        let d = 2.0;
        let off = Surface::from(OffsetSurface::new(&k, d, base, true, SS_UNKNOWN).unwrap());
        let uv = Point2::new(0.0, 0.75);
        let ev = off
            .evaluate_simple(&k, uv, 0, 0, EvaluateFlags::default())
            .unwrap();
        assert!(
            (ev[0][0] - Vec3::new(0.0, 0.0, d)).length() < 1e-12,
            "regular point must offset along +Z to (0, 0, {d}), got {:?}",
            ev[0][0]
        );

        // Even on a boundary where `S_u` is tiny enough for `get_singularities` to flag `SS_VMIN`,
        // `S(u, v) = (a (1 - 2 v) u, 100 v, 0)` at `v = 0` has regular normal `+Z` (`|S_u x S_v| =
        // 100 a >= tol`) while `S_uv x S_v` points along `-Z`. Retain `+Z` from actual tangents.
        let p_bdy = |u: f64, v: f64| CPoint::new(a * (1.0 - 2.0 * v) * u, 100.0 * v, 0.0, NOW);
        let net_bdy = vec![
            vec![p_bdy(0.0, 0.0), p_bdy(0.0, 1.0)],
            vec![p_bdy(1.0, 0.0), p_bdy(1.0, 1.0)],
        ];
        let base_bdy = Surface::from(
            BSplineSurface::from_data(1, 1, 1, 1, 3, 3, &net_bdy, &knots, &knots).unwrap(),
        );
        let off_bdy = Surface::from(OffsetSurface::new(&k, d, base_bdy, true, SS_UNKNOWN).unwrap());
        let ev_bdy = off_bdy
            .evaluate_simple(&k, Point2::new(0.5, 0.0), 0, 0, EvaluateFlags::default())
            .unwrap();
        assert!(
            (ev_bdy[0][0] - Vec3::new(0.5 * a, 0.0, d)).length() < 1e-12,
            "regular boundary point must keep +Z normal to ({}, 0, {d}), got {:?}",
            0.5 * a,
            ev_bdy[0][0]
        );

        // The same boundary 100 up, where `|S_u x S_v| = 100 a` falls under `tol` and the base's
        // record flags `SS_VMIN`: the collapsed-side limit must not take it for a pole either.
        let p_up = |u: f64, v: f64| CPoint::new(a * (1.0 - 2.0 * v) * u, 100.0 * v, 100.0, NOW);
        let net_up = vec![
            vec![p_up(0.0, 0.0), p_up(0.0, 1.0)],
            vec![p_up(1.0, 0.0), p_up(1.0, 1.0)],
        ];
        let base_up = Surface::from(
            BSplineSurface::from_data(1, 1, 1, 1, 3, 3, &net_up, &knots, &knots).unwrap(),
        );
        assert_ne!(base_singularities(&k, &base_up).unwrap() & SS_VMIN, 0);
        let off_up = Surface::from(OffsetSurface::new(&k, d, base_up, true, SS_VMIN).unwrap());
        let ev_up = off_up
            .evaluate_simple(&k, Point2::new(0.5, 0.0), 0, 0, EvaluateFlags::default())
            .unwrap();
        assert!(
            (ev_up[0][0] - Vec3::new(0.5 * a, 0.0, 100.0 + d)).length() < 1e-9,
            "regular boundary point must keep +Z normal, got {:?}",
            ev_up[0][0]
        );
    }

    /// #28776 review: a boundary that is short but does not collapse is not a pole. On
    /// `S(u, v) = (u f(v), v, 0)`, `f(v) = 2^-71 - 2^-34 v + 4 v^2` (positive, so the normal is
    /// `+Z` everywhere), `(0, 0)` has `|S_u| = 2^-71` and `N0 = 2^-71 Z` beside the cross limit
    /// `N1 = -2^-34 Z`: every tolerance on the derivatives takes it for a pole and the limit
    /// flips the normal to `-Z`, as does the base's zero-tangent repair (its tangent along
    /// `S_uv`). The boundary's control points do not coincide, so it is no pole, and the net
    /// proves `N0 = 2^-71 Z` nonzero (at `v = 0` the `v` basis is exact, `S_u = P10 - P00`), so
    /// the offset by `+1` is at `z = +1` in both evaluations.
    #[test]
    fn a_short_boundary_that_does_not_collapse_keeps_its_normal() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        let (a, b, c) = (det::powi(2.0_f64, -71), -(det::powi(2.0_f64, -34)), 4.0);
        // `f` and `y = v` as quadratic Bezier coefficients in v; S is linear in u
        let f = [a, a + 0.5 * b, a + b + c];
        let y = [0.0, 0.5, 1.0];
        let net = vec![
            (0..3).map(|j| CPoint::new(0.0, y[j], 0.0, NOW)).collect(),
            (0..3).map(|j| CPoint::new(f[j], y[j], 0.0, NOW)).collect(),
        ];
        let base = Surface::from(
            BSplineSurface::from_data(
                1,
                2,
                1,
                2,
                3,
                5,
                &net,
                &[0.0, 0.0, 1.0, 1.0],
                &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let off = Surface::from(OffsetSurface::new(&k, 1.0, base, true, SS_UNKNOWN).unwrap());
        let uv = Point2::new(0.0, 0.0);
        let plain = off
            .evaluate(&k, uv, 0, 0, EvaluateFlags::default())
            .unwrap();
        let simple = off
            .evaluate_simple(&k, uv, 0, 0, EvaluateFlags::default())
            .unwrap();
        for (how, point) in [("plain", plain[0][0]), ("simple", simple[0][0])] {
            assert!(
                (point - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-9,
                "{how}: {point:?}"
            );
        }
    }

    /// #28777 review: a boundary that is merely very short is no pole, though its control points
    /// coincide to the collapse test's tolerance (relative to the coordinates, about 1). On
    /// `S(u, v) = (1 + u f(v), v, 0)`, `f(v) = 2^-48 - 2^-23 v + 4 v^2` (positive: its
    /// discriminant `2^-46 - 2^-44` is negative, so the normal is `+Z` everywhere), `(u, 0)` has
    /// `|S_u| = 2^-48` and `N0 = 2^-48 Z` beside the cross limit `N1 = -2^-23 Z`, `|N0|` far above
    /// `10 EFF_ZERO |N1|` times the span across the boundary: the limit `s N1 / |N1|` is `-Z`, the
    /// true normal `+Z`, so the offset by `+1` is at `z = +1`, not `-1`: in a plain evaluation,
    /// which steps off the boundary, and in a `Simple` one, whose normal is the base's numerator,
    /// proved nonzero from the net ([`proved_base_normal`]).
    #[test]
    fn a_very_short_boundary_is_no_pole_where_its_cross_product_is_not_negligible() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        let (a, b, c) = (det::powi(2.0_f64, -48), -(det::powi(2.0_f64, -23)), 4.0);
        // `f` and `y = v` as quadratic Bezier coefficients in v; S is linear in u
        let f = [a, a + 0.5 * b, a + b + c];
        let y = [0.0, 0.5, 1.0];
        let net = vec![
            (0..3).map(|j| CPoint::new(1.0, y[j], 0.0, NOW)).collect(),
            (0..3)
                .map(|j| CPoint::new(1.0 + f[j], y[j], 0.0, NOW))
                .collect(),
        ];
        let base = Surface::from(
            BSplineSurface::from_data(
                1,
                2,
                1,
                2,
                3,
                5,
                &net,
                &[0.0, 0.0, 1.0, 1.0],
                &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let off = Surface::from(OffsetSurface::new(&k, 1.0, base, true, SS_UNKNOWN).unwrap());
        for u in [0.0, 0.5] {
            let uv = Point2::new(u, 0.0);
            let plain = off
                .evaluate(&k, uv, 0, 0, EvaluateFlags::default())
                .unwrap();
            // the offset's side is the point of this test: `z = +1` at every `u`; a plain
            // evaluation's step-off extrapolation is only second-order exact along the
            // boundary, so the whole point is asserted at `u = 0` alone, where it is exact
            let at = plain[0][0];
            assert!((at.z - 1.0).abs() < 1e-9, "plain at u = {u}: {at:?}");
            if u == 0.0 {
                assert!((at - Vec3::new(1.0, 0.0, 1.0)).length() < 1e-9, "{at:?}");
            }
            let simple = off
                .evaluate_simple(&k, uv, 0, 0, EvaluateFlags::default())
                .unwrap()[0][0];
            assert!(
                (simple - Vec3::new(1.0, 0.0, 1.0)).length() < 1e-9,
                "simple at u = {u}: {simple:?}"
            );
        }
    }

    /// #28776 review: at a smooth pole the exact offset derivative across the boundary is taken
    /// only where it does not vanish, as a plain evaluation never returns a vanishing first
    /// derivative. `S(u, v) = (v, u v, v^2 / 2)` collapses at `v = 0` with normal `-Z` there;
    /// its row `u = 0` is the parabola `z = x^2 / 2`, of radius of curvature 1 at the pole, so
    /// the offset by `-1` passes through its centre `(0, 0, 1)` with `O_v = 0`. The point is the
    /// exact limit for every `u`; `O_v` is the exact `(0, u, 0)` where `u > 0` and the
    /// step-off's nonzero one at `u = 0`.
    #[test]
    fn a_plain_evaluation_at_a_smooth_pole_keeps_a_nonzero_tangent() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        let x = [0.0, 0.5, 1.0];
        let z = [0.0, 0.0, 0.5];
        let net = vec![
            (0..3).map(|j| CPoint::new(x[j], 0.0, z[j], NOW)).collect(),
            (0..3).map(|j| CPoint::new(x[j], x[j], z[j], NOW)).collect(),
        ];
        let base = Surface::from(
            BSplineSurface::from_data(
                1,
                2,
                1,
                2,
                3,
                5,
                &net,
                &[0.0, 0.0, 1.0, 1.0],
                &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let off = Surface::from(OffsetSurface::new(&k, -1.0, base, true, SS_UNKNOWN).unwrap());
        let flags = EvaluateFlags {
            only_upper_half: true,
            ..EvaluateFlags::default()
        };
        for u in [0.0, 0.5, 1.0] {
            let plain = off.evaluate(&k, Point2::new(u, 0.0), 1, 1, flags).unwrap();
            assert!(
                (plain[0][0] - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-12,
                "u={u}: point {:?}",
                plain[0][0]
            );
            let o_v = plain[0][1];
            assert!(o_v.length() > 0.0, "u={u}: O_v vanishes");
            if u > 0.0 {
                assert!(
                    (o_v - Vec3::new(0.0, u, 0.0)).length() < 1e-12,
                    "u={u}: O_v {o_v:?}"
                );
            }
        }
    }

    /// #30453 merged with #28776: a plain evaluation's derivative along a smooth pole is
    /// upstream's nonzero length along the exact limit direction `s O_uv = s (B_uv + d N_uv)`,
    /// which leaves `B_uv` where that is no principal direction. `S(u, v) = (v, u v, v^2 / 2 +
    /// c u v^2)` is the graph `z = x^2 / 2 + c x y`, collapsed at `v = 0` with normal `-Z`;
    /// `B_uv = (0, 1, 0)` is no eigenvector of the Hessian `[[1, c], [c, 0]]` for `c = 1`. The
    /// direction at the pole is that of `O_u(u, h) / h` at `h = 1e-6` (they differ by `O(h)`),
    /// and `B_uv`'s lies `atan(1/2)` off it at `d = -0.5`: `N_uv = (c, 0, 0)` (the normal
    /// `(f_x, f_y, -1) / |..|` turns along `y = u v`), `O_uv = (-1/2, 1, 0)`.
    #[test]
    fn a_plain_evaluation_along_a_smooth_pole_takes_the_offsets_limit_direction() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        let c = 1.0;
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.5, 0.0, 0.0, NOW),
                CPoint::new(1.0, 0.0, 0.5, NOW),
            ],
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.5, 0.5, 0.0, NOW),
                CPoint::new(1.0, 1.0, 0.5 + c, NOW),
            ],
        ];
        let base = Surface::from(
            BSplineSurface::from_data(
                1,
                2,
                1,
                2,
                3,
                5,
                &net,
                &[0.0, 0.0, 1.0, 1.0],
                &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let d = -0.5;
        let off = Surface::from(OffsetSurface::new(&k, d, base, true, SS_UNKNOWN).unwrap());
        let flags = EvaluateFlags {
            only_upper_half: true,
            non_zero_tangents: true,
            ..EvaluateFlags::default()
        };
        let angle = |a: Vec3, b: Vec3| a.unitize().unwrap().cross(b.unitize().unwrap()).length();
        for u in [0.0, 0.5, 1.0] {
            let at_pole = off.evaluate(&k, Point2::new(u, 0.0), 1, 1, flags).unwrap();
            assert!(
                (at_pole[0][0] - Vec3::new(0.0, 0.0, -d)).length() < 1e-12,
                "u={u}: point {:?}",
                at_pole[0][0]
            );
            let o_u = at_pole[1][0];
            assert!(o_u.length() > 0.0, "u={u}: O_u vanishes");
            let beside = off.evaluate(&k, Point2::new(u, 1e-6), 1, 1, flags).unwrap();
            let limit = beside[1][0];
            assert!(o_u.dot(limit) > 0.0, "u={u}: O_u {o_u:?} against {limit:?}");
            assert!(angle(o_u, limit) < 1e-5, "u={u}: O_u {o_u:?} off {limit:?}");
            assert!(
                angle(Vec3::new(-0.5, 1.0, 0.0), o_u) < 1e-12,
                "u={u}: O_u {o_u:?} not along O_uv = (-1/2, 1, 0)"
            );
            assert!(
                angle(Vec3::new(0.0, 1.0, 0.0), limit) > 0.4,
                "u={u}: B_uv along {limit:?}"
            );
        }
    }

    /// #28777 (review): the limit normal's derivative along a pole, `n' = s P(N1_t) / |N1|`, and
    /// the limit direction `s O_uv` that takes it in, against central differences of the exact
    /// normal. `S(u, v) = v C(u) + v^2 E(u)`, `C = (1, a u, a u^2)`, `E = (0.2 u, 0.1, 0.3 + 0.4
    /// u)`, collapses at `v = 0`, where its normal `N(u, v) = (C' + v E') x (C + 2 v E) / |..|`
    /// (the cross product over `v`) turns along the boundary: `n' = N_u(u, 0)`, `O_uv = B_uv + d
    /// N_uv(u, 0)`. The review's `a = 2^-50` at `u = 0` gives `n' = (0, 2, 0)` exactly, not the
    /// zero a smooth pole's constant normal would.
    #[test]
    fn a_poles_normal_derivatives_are_the_exact_limits() {
        let derivatives = |a: f64, u: f64| {
            let mut m = vec![vec![Vec3::ZERO; 5]; 5];
            m[0][1] = Vec3::new(1.0, a * u, a * u * u);
            m[1][1] = Vec3::new(0.0, a, 2.0 * a * u);
            m[2][1] = Vec3::new(0.0, 0.0, 2.0 * a);
            m[0][2] = 2.0 * Vec3::new(0.2 * u, 0.1, 0.3 + 0.4 * u);
            m[1][2] = 2.0 * Vec3::new(0.2, 0.0, 0.4);
            m
        };
        let normal = |a: f64, u: f64, v: f64| {
            let c = Vec3::new(1.0, a * u, a * u * u);
            let c_u = Vec3::new(0.0, a, 2.0 * a * u);
            let e = Vec3::new(0.2 * u, 0.1, 0.3 + 0.4 * u);
            let e_u = Vec3::new(0.2, 0.0, 0.4);
            (c_u + v * e_u).cross(c + 2.0 * v * e).unitize().unwrap()
        };
        let d = 0.7;
        let (a, u, h) = (0.5, 0.3, 1e-4);
        let m = derivatives(a, u);
        let pole = PoleLimit::of(m.clone(), [m[1][0], m[0][1]], true, 1.0)
            .unwrap()
            .expect("an order-1 pole");
        let n_u = (normal(a, u + h, 0.0) - normal(a, u - h, 0.0)) / (2.0 * h);
        assert!(
            (pole.collapsed_dn - n_u).length() < 1e-7,
            "{:?} against {n_u:?}",
            pole.collapsed_dn
        );
        let n_v = (normal(a, u, h) - normal(a, u, -h)) / (2.0 * h);
        let regular = pole.regular_dn(m[0][1]).unwrap();
        assert!(
            (regular - n_v).length() < 1e-7,
            "{regular:?} against {n_v:?}"
        );
        let n_uv = (normal(a, u + h, h) - normal(a, u - h, h) - normal(a, u + h, -h)
            + normal(a, u - h, -h))
            / (4.0 * h * h);
        let o_uv = m[1][1] + d * n_uv;
        let along = pole.collapsed_direction(&m, d).unwrap();
        assert!((along - o_uv).length() < 1e-6, "{along:?} against {o_uv:?}");
        // `n'` is far from zero here, so the terms in it are exercised
        assert!(pole.collapsed_dn.length() > 0.1);

        let a = det::powi(2.0, -50);
        let m = derivatives(a, 0.0);
        let pole = PoleLimit::of(m.clone(), [m[1][0], m[0][1]], true, 1.0)
            .unwrap()
            .expect("an order-1 pole");
        assert!(
            (pole.collapsed_dn - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-12,
            "{:?}",
            pole.collapsed_dn
        );
    }

    /// #28777 (review): an offset of a collapsed boundary whose normal turns along it, evaluated
    /// there, takes the exact limits, not the repaired normal's zero derivative. `S(u, v) = v
    /// C(u)`, `C = (1, a u, a u^2)` (a quadratic in u, linear in v), collapses at `v = 0`; its
    /// normal `C' x C / |..| = g / |g|`, `g = (-a u^2, 2 u, -1)`, does not depend on `v`, so the
    /// offset by `d` is `O(u, 0) = d g / |g|` there, `O_u = d (g / |g|)'` and `O_v = C(u)`. At
    /// `a = 1` the leaving tangents are no plane's; at the review's `a = 2^-50` they lie within
    /// their rounding of one, and at `u = 0` its `O_u = (0, 2, 0)` (`d = 1`), not zero. A Simple
    /// evaluation with the mixed derivative takes it too, `O_uv = C'(u)`.
    #[test]
    fn an_offset_at_a_collapsed_boundary_whose_normal_turns_takes_its_limits() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        let d = 1.0;
        for a in [1.0, det::powi(2.0, -50)] {
            let c = [(1.0, 0.0, 0.0), (1.0, 0.5 * a, 0.0), (1.0, a, a)];
            let net: Vec<Vec<CPoint>> = c
                .iter()
                .map(|&(x, y, z)| vec![CPoint::new(0.0, 0.0, 0.0, NOW), CPoint::new(x, y, z, NOW)])
                .collect();
            let base = Surface::from(
                BSplineSurface::from_data(
                    2,
                    1,
                    2,
                    1,
                    5,
                    3,
                    &net,
                    &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                    &[0.0, 0.0, 1.0, 1.0],
                )
                .unwrap(),
            );
            let off = Surface::from(OffsetSurface::new(&k, d, base, true, SS_UNKNOWN).unwrap());
            for u in [0.0, 0.5, 1.0] {
                let g = Vec3::new(-a * u * u, 2.0 * u, -1.0);
                let g_u = Vec3::new(-2.0 * a * u, 2.0, 0.0);
                let r = g.length();
                let r_u = g.dot(g_u) / r;
                let point = d * g / r;
                let o_u = d * (g_u * r - g * r_u) / (r * r);
                let o_v = Vec3::new(1.0, a * u, a * u * u);
                let uv = Point2::new(u, 0.0);
                let simple = off
                    .evaluate_simple(&k, uv, 1, 1, EvaluateFlags::default())
                    .unwrap();
                let plain = off
                    .evaluate(
                        &k,
                        uv,
                        1,
                        1,
                        EvaluateFlags {
                            only_upper_half: true,
                            ..EvaluateFlags::default()
                        },
                    )
                    .unwrap();
                for (how, m) in [("simple", &simple), ("plain", &plain)] {
                    assert!(
                        (m[0][0] - point).length() < 1e-12,
                        "a={a} u={u} {how}: point {:?} against {point:?}",
                        m[0][0]
                    );
                    assert!(
                        (m[1][0] - o_u).length() < 1e-12,
                        "a={a} u={u} {how}: O_u {:?} against {o_u:?}",
                        m[1][0]
                    );
                    assert!(
                        (m[0][1] - o_v).length() < 1e-12,
                        "a={a} u={u} {how}: O_v {:?} against {o_v:?}",
                        m[0][1]
                    );
                }
                // the normal does not depend on `v`: `O_uv = B_uv = C'(u)`
                let o_uv = Vec3::new(0.0, a, 2.0 * a * u);
                assert!(
                    (simple[1][1] - o_uv).length() < 1e-12,
                    "a={a} u={u}: O_uv {:?} against {o_uv:?}",
                    simple[1][1]
                );
            }
        }
    }

    /// #28777 (review): an offset where the base's tangents are nearly parallel, the net's proof
    /// of the normal (`proved_base_normal`) not bounding its direction to the tolerance, is
    /// either within the tolerance of the exact offset or refused typed, never displaced along
    /// the proof's unbounded direction. The parallelogram `S(u, v) = u p + v q`,
    /// `p = (1/2, 1/2, 1/2)`, `q = (1/2, 1/2 + a, 1/2 - a)`, `a = 2^-40`, has the normal
    /// `(-2, 1, 1) / sqrt 6` everywhere (`p x q = a (-1, 1/2, 1/2)`), so its offset by `d = 1000`
    /// is `S + d (-2, 1, 1) / sqrt 6`. Every corner is exact in doubles, the far one
    /// `p + q = (1, 1 + a, 1 - a)` too (#28777 review: with `p = (1, 1, 1)` it was
    /// `(2, 2 + a, 2 - a)`, which rounds to `(2, 2, 2 - a)`, and the net was no parallelogram).
    /// `|p x q| = a sqrt(3/2) ~ 1.1e-12` lies below the evaluator's tolerance, so the proof is
    /// asked, and its enclosure excludes zero (with `a = 2^-52` it did not, and the proof's guard
    /// on the direction was never reached); its width `rho ~ 3e-14` turns the direction by up to
    /// `rho / |p x q| ~ 3e-2`, which the guard (`2 |d| rho <= tol |p x q|`) refuses: without it
    /// the point at `(1, 1/4)` is `0.019` off. The parameters are dyadic, where the tangents the
    /// evaluator falls back to are exact.
    #[test]
    fn an_offset_of_nearly_parallel_tangents_is_exact_or_refused_typed() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        let a = det::powi(2.0, -40);
        let (p, q) = (Vec3::new(0.5, 0.5, 0.5), Vec3::new(0.5, 0.5 + a, 0.5 - a));
        // the net is the parallelogram itself: its far corner is `p + q` without rounding
        assert_eq!(p + q, Vec3::new(1.0, 1.0 + a, 1.0 - a));
        assert_eq!((p + q) - p, q);
        assert_eq!((p + q) - q, p);
        let corner = |v: Vec3| CPoint::new(v.x, v.y, v.z, NOW);
        let net = vec![
            vec![corner(Vec3::ZERO), corner(q)],
            vec![corner(p), corner(p + q)],
        ];
        let base = Surface::from(
            BSplineSurface::from_data(
                1,
                1,
                1,
                1,
                3,
                3,
                &net,
                &[0.0, 0.0, 1.0, 1.0],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let d = 1000.0;
        let off = Surface::from(OffsetSurface::new(&k, d, base, true, SS_UNKNOWN).unwrap());
        let n = Vec3::new(-2.0, 1.0, 1.0) / 6.0_f64.sqrt();
        let refused = SolidError::surface(OP_EVAL, SurfaceFailure::NoNormal).to_string();
        let (mut exact, mut typed) = (0, 0);
        for (u, v) in [(0.0, 0.0), (0.5, 0.5), (1.0, 0.25), (0.25, 1.0)] {
            let at = p * u + q * v + d * n;
            for plain in [false, true] {
                let flags = EvaluateFlags {
                    only_upper_half: true,
                    ..EvaluateFlags::default()
                };
                let m = if plain {
                    off.evaluate(&k, Point2::new(u, v), 0, 0, flags)
                } else {
                    off.evaluate_simple(&k, Point2::new(u, v), 0, 0, flags)
                };
                match m {
                    Ok(m) => {
                        assert!(
                            (m[0][0] - at).length() <= 1e-9,
                            "({u}, {v}) plain={plain}: {:?} against {at:?}",
                            m[0][0]
                        );
                        exact += 1;
                    }
                    Err(e) => {
                        assert_eq!(e.to_string(), refused, "({u}, {v}) plain={plain}");
                        typed += 1;
                    }
                }
            }
        }
        assert_eq!(exact + typed, 8);
    }

    /// Regression for #30042: `signed_offset_along` recovers the exact signed offset distance
    /// along the base surface's unit normal without adding and subtracting large base-point
    /// coordinates (which loses ULP precision far from the origin).
    #[test]
    fn signed_offset_along_preserves_exact_distance_far_from_origin() {
        use crate::surface::cone::Cone;
        use crate::surface::sphere::{Sphere, SphereOptions};

        let k = Kernel::default();
        for origin in [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(100_000.0, -200_000.0, 50_000.0),
            Point3::new(1e8, -2e8, 5e7),
        ] {
            let cyl = Surface::from(
                Cone::new_cylinder_unbounded(&k, origin, Vec3::X, Vec3::Y, 5.0, false, false)
                    .unwrap(),
            );
            let mut off = OffsetSurface::new(&k, -5.0, cyl.clone(), true, SS_UNKNOWN).unwrap();
            let uv = Point2::new(0.25, 0.5);
            let n = cyl.evaluate_normal(&k, uv, Side::Left, Side::Left).unwrap();
            let dist = off.signed_offset_along_extending(&k, uv, n).unwrap();
            assert!(
                (dist - (-5.0)).abs() == 0.0,
                "origin {origin:?}: expected exact -5.0, got {dist:.17e}"
            );

            // Nested offset: outer step is exact even when outer + inner cancels to 0.
            let nested =
                OffsetSurface::new(&k, 5.0, Surface::from(off.clone()), true, SS_UNKNOWN).unwrap();
            let n_inner = Surface::from(off)
                .evaluate_normal(&k, uv, Side::Left, Side::Left)
                .unwrap();
            let step = nested.signed_offset_along(&k, uv, n_inner).unwrap();
            assert!(
                (step - 5.0).abs() == 0.0,
                "origin {origin:?}: nested expected exact +5.0, got {step:.17e}"
            );

            // Zero offset returns 0.0 directly.
            let zero = OffsetSurface::new(&k, 0.0, cyl.clone(), true, SS_UNKNOWN).unwrap();
            assert_eq!(zero.signed_offset_along(&k, uv, n).unwrap(), 0.0);

            // Inside-out sphere: sign matches `(q - p).dot(n)` and magnitude is exact.
            let domain = Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0);
            let sphere = Sphere::new(
                &k,
                origin,
                Vec3::X,
                Vec3::Y,
                domain,
                5.0,
                SphereOptions {
                    swap_uv: false,
                    inside_out: true,
                    circle_nurb: None,
                },
            )
            .unwrap();
            let s_surf = Surface::from(sphere);
            let s_off = OffsetSurface::new(&k, -5.0, s_surf.clone(), true, SS_UNKNOWN).unwrap();
            let s_uv = Point2::new(0.25, 0.5);
            let s_p = s_surf.evaluate_point(&k, s_uv).unwrap();
            let s_q = s_off.evaluate_point(&k, s_uv).unwrap();
            let s_n = s_surf
                .evaluate_normal(&k, s_uv, Side::Left, Side::Left)
                .unwrap();
            let s_dist = s_off.signed_offset_along(&k, s_uv, s_n).unwrap();
            let approx = (s_q - s_p).dot(s_n);
            assert_eq!(s_dist.abs(), 5.0);
            assert_eq!(
                s_dist.signum(),
                approx.signum(),
                "origin {origin:?}: sign mismatch s_dist={s_dist} approx={approx}"
            );
        }
    }

    /// Regression for #30453: non-Simple evaluation (`non_zero_tangents = true`) of an offset
    /// ellipsoid at its smooth collapsed boundary poles must return the exact limit point
    /// (for both `hod = 1` and `hod = 2`), and near-pole `hod = 2` evaluation must avoid
    /// `O(eps / d^2)` normal-derivative cancellation so `is_singularity(..., pt_test_only = true)`
    /// still recognizes the pole.
    #[test]
    fn non_simple_smooth_pole_evaluation_is_exact_and_near_pole_stays_singular() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::sphere::{Sphere, SphereOptions};

        let k = Kernel::default();
        let domain = Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0);
        let mut sphere = Sphere::new(
            &k,
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            domain,
            10.0,
            SphereOptions {
                swap_uv: false,
                inside_out: false,
                circle_nurb: None,
            },
        )
        .unwrap();
        sphere.make_nurb(&k).unwrap();
        let mut bspline = sphere.base().base().clone();
        bspline
            .transform(&Axis2Placement::default(), Some(Vec3::new(1.0, 1.0, 2.0)))
            .unwrap();
        let base = Surface::from(bspline);

        for d in [1.0_f64, -1.0_f64] {
            let off =
                Surface::from(OffsetSurface::new(&k, d, base.clone(), true, SS_UNKNOWN).unwrap());
            for (v, expected_z, expected_nz) in [(0.0, -(20.0 + d), -1.0), (1.0, 20.0 + d, 1.0)] {
                let uv = Point2::new(0.0, v);
                let expected_pt = Point3::new(0.0, 0.0, expected_z);

                // IsoCurve meridian evaluation: (hu=0, hv=1, only_upper_half=false, non_zero_tangents=true).
                let ev_iso = off
                    .evaluate(
                        &k,
                        uv,
                        0,
                        1,
                        EvaluateFlags {
                            u_side: Side::Left,
                            v_side: Side::Left,
                            only_upper_half: false,
                            non_zero_tangents: true,
                        },
                    )
                    .unwrap();
                assert!(
                    (ev_iso[0][0] - expected_pt).length() < 1e-12,
                    "d={d} v={v}: iso pole point {:?} vs {expected_pt:?}",
                    ev_iso[0][0]
                );

                // 1st-derivative evaluation: exact pole point, non-zero tangents with outward normal.
                let ev_d1 = off
                    .evaluate(
                        &k,
                        uv,
                        1,
                        1,
                        EvaluateFlags {
                            u_side: Side::Left,
                            v_side: Side::Left,
                            only_upper_half: true,
                            non_zero_tangents: true,
                        },
                    )
                    .unwrap();
                assert!(
                    (ev_d1[0][0] - expected_pt).length() < 1e-12,
                    "d={d} v={v}: d1 pole point {:?} vs {expected_pt:?}",
                    ev_d1[0][0]
                );
                let n_dir = ev_d1[1][0].cross(ev_d1[0][1]).unitize().unwrap();
                assert!(
                    (n_dir.z - expected_nz).abs() < 1e-10,
                    "d={d} v={v}: d1 normal {n_dir:?} vs z={expected_nz}"
                );

                // 2nd-derivative evaluation (local_point_solve): exact pole point.
                let ev_d2 = off
                    .evaluate(
                        &k,
                        uv,
                        2,
                        2,
                        EvaluateFlags {
                            u_side: Side::Left,
                            v_side: Side::Left,
                            only_upper_half: true,
                            non_zero_tangents: true,
                        },
                    )
                    .unwrap();
                assert!(
                    (ev_d2[0][0] - expected_pt).length() < 1e-12,
                    "d={d} v={v}: d2 pole point {:?} vs {expected_pt:?}",
                    ev_d2[0][0]
                );
            }

            // Near-pole parameters (e.g. a dropped trim curve 1e-9 from the pole):
            // `is_singularity(..., pt_test_only = true)` must still flag the pole.
            for v_near in [1.0e-9, 1.0 - 1.0e-9] {
                let sing = off
                    .is_singularity(&k, Point2::new(0.0, v_near), 2.0e-5, true)
                    .unwrap();
                assert!(
                    sing.singular && sing.direction == SurfParamType::U,
                    "d={d} v_near={v_near}: expected U singularity, got {sing:?}"
                );
            }
        }
    }

    /// Regression for #30660 review: a regular degree-1x2 B-spline
    /// `S(u, v) = ((1e-7 + v) u, v, 10000 v^2)` on `[0, 1]^2` has no collapsed pole at `v = 0`
    /// (`S(1, 0) - S(0, 0) = 1e-7 >> EFF_ZERO`), so evaluating `(0, 0)` with `(hu, hv) = (0, 2)`
    /// and `non_zero_tangents = true` must stay on the direct recurrence (exact `O_vv = (0, 0,
    /// 4_020_000)` at `d = -0.01`, and non-zero repaired `O_v` at `d = 0.00005` where `O_v = 0`).
    #[test]
    fn regular_narrow_strip_keeps_direct_second_derivative_and_nonzero_tangent_repair() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        // Bezier control points in v for (1e-7 + v) u, v, 10000 v^2 on v in [0, 1]:
        // v = 0 -> (1e-7 u, 0, 0); v_mid -> ((1e-7 + 0.5) u, 0.5, 0); v = 1 -> ((1e-7 + 1) u, 1, 10000).
        let row = |u: f64| {
            vec![
                CPoint::new(1.0e-7 * u, 0.0, 0.0, NOW),
                CPoint::new((1.0e-7 + 0.5) * u, 0.5, 0.0, NOW),
                CPoint::new((1.0e-7 + 1.0) * u, 1.0, 10_000.0, NOW),
            ]
        };
        let net = vec![row(0.0), row(1.0)];
        let u_knots = [0.0, 0.0, 1.0, 1.0];
        let v_knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let base = Surface::from(
            BSplineSurface::from_data(1, 2, 1, 2, 3, 5, &net, &u_knots, &v_knots).unwrap(),
        );
        let flags = EvaluateFlags {
            u_side: Side::Left,
            v_side: Side::Left,
            only_upper_half: false,
            non_zero_tangents: true,
        };

        // Direct recurrence at d = -0.01: B_vv = (0, 0, 20000), N_vv = (0, 0, -4e8) =>
        // O_vv = (0, 0, 20000 + (-0.01) * (-4e8)) = (0, 0, 4_020_000).
        let off =
            Surface::from(OffsetSurface::new(&k, -0.01, base.clone(), true, SS_UNKNOWN).unwrap());
        let ev = off
            .evaluate(&k, Point2::new(0.0, 0.0), 0, 2, flags)
            .unwrap();
        assert!(
            (ev[0][2] - Vec3::new(0.0, 0.0, 4_020_000.0)).length() < 1.0,
            "expected direct O_vv ≈ (0, 0, 4_020_000), got {:?}",
            ev[0][2]
        );

        // Offset d = 0.00005 makes raw O_v = 0 at (0, 0); non_zero_tangents = true must still
        // pass through tangent repair and return a non-zero O_v.
        let off_zero =
            Surface::from(OffsetSurface::new(&k, 0.00005, base, true, SS_UNKNOWN).unwrap());
        let ev_zero = off_zero
            .evaluate(&k, Point2::new(0.0, 0.0), 0, 2, flags)
            .unwrap();
        assert!(
            ev_zero[0][1].length() > EFF_ZERO,
            "expected repaired non-zero O_v, got {:?}",
            ev_zero[0][1]
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
