
    use super::*;
    use crate::nurbs::math::NOW;

    fn section(z: f64, r: f64) -> Curve {
        let pts = (0..4)
            .map(|j| CPoint::new(f64::from(j), r * f64::from(j % 2), z, NOW))
            .collect();
        Curve::new(pts, 2, vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0]).unwrap()
    }

    fn sections() -> Vec<Curve> {
        (0..4)
            .map(|i| section(2.0 * f64::from(i), 0.5 + 0.1 * f64::from(i)))
            .collect()
    }

    #[test]
    fn interpolates_cross_sections() {
        for dir in [Direction::U, Direction::V] {
            let mut cs = sections();
            let mut opt = SkinBoundaryOptions {
                deg: 3,
                dir,
                cmp: true,
                ..SkinBoundaryOptions::default()
            };
            let s = create_skin_srf_boundary_continuity(&mut cs, &mut opt).unwrap();
            let (u, v) = if dir == Direction::U {
                (1.0, 0.25)
            } else {
                (0.25, 1.0)
            };
            let p = s.eval(u, v, Side::Left, Side::Left).unwrap();
            let q = cs[3].eval(0.25, Side::Left).unwrap();
            assert!((p - q).length() < 1e-9, "{dir:?}");
        }
    }

    #[test]
    fn derivative_strips_add_rows() {
        let mut cs = sections();
        let strip = |c: &Curve, sgn: f64| {
            let row: Vec<CPoint> = c.cpts().to_vec();
            let off: Vec<CPoint> = row
                .iter()
                .map(|p| CPoint::new(p.x, p.y, p.z + sgn, NOW))
                .collect();
            let net = if sgn < 0.0 {
                vec![off, row]
            } else {
                vec![row, off]
            };
            Surface::new(net, 1, 2, vec![0.0, 0.0, 1.0, 1.0], c.knots().to_vec()).unwrap()
        };
        let d0 = strip(&cs[0], -1.0);
        let d1 = strip(&cs[3], 1.0);
        for cnt in [BoundaryContinuity::C1, BoundaryContinuity::G1] {
            let mut opt = SkinBoundaryOptions {
                der: Some([Some(d0.clone()), Some(d1.clone())]),
                cnt: [cnt; 2],
                deg: 3,
                ..SkinBoundaryOptions::default()
            };
            let s = create_skin_srf_boundary_continuity(&mut cs, &mut opt).unwrap();
            assert_eq!(s.n(), 5);
        }
    }

    #[test]
    fn a_skin_keeps_a_shallow_rational_section_exact() {
        let w = 0.99965;
        let mut cs: Vec<Curve> = (0..4)
            .map(|i| {
                let z = f64::from(i) * 200.0;
                Curve::new(
                    vec![
                        CPoint::new(0.0, 0.0, z, 1.0),
                        CPoint::new(75.0 * w, 9.0 * w, z * w, w),
                        CPoint::new(150.0, 15.0, z, 1.0),
                    ],
                    2,
                    vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                )
                .unwrap()
            })
            .collect();
        let expected = cs[0].eval(0.5, Side::Left).unwrap();
        let mut opt = SkinBoundaryOptions {
            deg: 3,
            dir: Direction::U,
            cmp: true,
            ..SkinBoundaryOptions::default()
        };
        let surface = create_skin_srf_boundary_continuity(&mut cs, &mut opt).unwrap();
        let actual = surface.eval(0.0, 0.5, Side::Left, Side::Left).unwrap();
        assert!(
            cs[0].is_rational(),
            "the section's unequal weights must be kept"
        );
        assert!(
            (actual - expected).length() < 1e-9,
            "skin {actual:?}, section {expected:?}"
        );
    }

    #[test]
    fn a_skin_keeps_a_shallow_rational_rail_exact() {
        let w = 0.99965;
        let rail = Curve::new(
            vec![
                CPoint::new(0.0, 0.0, 0.0, 1.0),
                CPoint::new(w, 0.0, 3.0 * w, w),
                CPoint::new(0.0, 0.0, 6.0, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let ts = vec![0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
        let mut cs: Vec<Curve> = ts
            .iter()
            .map(|&t| {
                let p = rail.eval(t, Side::Left).unwrap();
                Curve::new(
                    vec![
                        CPoint::new(p.x, p.y, p.z, 1.0),
                        CPoint::new(p.x + 3.0, p.y, p.z, 1.0),
                    ],
                    1,
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .unwrap()
            })
            .collect();
        let sections = cs.clone();
        let expected = rail.eval(0.5, Side::Left).unwrap();
        let mut opt = SkinBoundaryOptions {
            rail: Some([Some(rail), None]),
            ts: Some(ts.clone()),
            deg: 3,
            dir: Direction::U,
            cmp: true,
            ..SkinBoundaryOptions::default()
        };
        let surface = create_skin_srf_boundary_continuity(&mut cs, &mut opt).unwrap();
        let actual = surface.eval(0.5, 0.0, Side::Left, Side::Left).unwrap();
        assert!(
            (actual - expected).length() < 1e-9,
            "skin {actual:?}, rail {expected:?}"
        );
        // The rail and the sections share a homogeneous endpoint. Test the
        // section inside the sheet as well as the rail along its edge.
        for (t, section) in ts.into_iter().zip(sections) {
            for v in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let point = surface.eval(t, v, Side::Left, Side::Left).unwrap();
                let expected = section.eval(v, Side::Left).unwrap();
                assert!(
                    (point - expected).length() < 1e-9,
                    "skin {point:?}, section {expected:?} at ({t}, {v})"
                );
            }
        }
    }

    #[test]
    fn a_skin_keeps_a_shallow_rational_derivative_strip() {
        let w = 0.99965;
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let mut cs: Vec<Curve> = (0..4)
            .map(|i| {
                let z = f64::from(i);
                Curve::new(
                    (0..3)
                        .map(|j| CPoint::new(f64::from(j), 0.0, z, NOW))
                        .collect(),
                    2,
                    knots.clone(),
                )
                .unwrap()
            })
            .collect();
        // At the attached boundary u=1 all weights are 1. On u=0 the middle
        // weight is w, so at v=1/2 the boundary's cross derivative is exactly
        // (0, 0, (1+w)/2), by the rational quotient rule.
        let strip = Surface::new(
            vec![
                vec![
                    CPoint::new(0.0, 0.0, -1.0, 1.0),
                    CPoint::new(w, 0.0, -w, w),
                    CPoint::new(2.0, 0.0, -1.0, 1.0),
                ],
                vec![
                    CPoint::new(0.0, 0.0, 0.0, 1.0),
                    CPoint::new(1.0, 0.0, 0.0, 1.0),
                    CPoint::new(2.0, 0.0, 0.0, 1.0),
                ],
            ],
            1,
            2,
            vec![0.0, 0.0, 1.0, 1.0],
            knots,
        )
        .unwrap();
        let expected = (1.0 + w) / 2.0;
        let mut opt = SkinBoundaryOptions {
            der: Some([Some(strip), None]),
            cnt: [BoundaryContinuity::C1; 2],
            ts: Some(vec![0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0]),
            deg: 3,
            dir: Direction::U,
            cmp: true,
            ..SkinBoundaryOptions::default()
        };
        let surface = create_skin_srf_boundary_continuity(&mut cs, &mut opt).unwrap();
        let d = surface
            .derivs(0.0, 0.5, Side::Left, Side::Left, false, 1, 1)
            .unwrap();
        assert!(
            (d[1][0].z - expected).abs() < 1e-9,
            "skin derivative {:?}, expected z {expected}",
            d[1][0]
        );
    }

    #[test]
    fn two_rails_with_distinct_weights_keep_multispan_sections() {
        let w = 0.99965;
        let rail = Curve::new(
            vec![
                CPoint::new(0.0, 0.0, 0.0, 1.0),
                CPoint::new(w, 0.0, 3.0 * w, w),
                CPoint::new(0.0, 0.0, 6.0, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let right = Curve::new(
            vec![
                CPoint::new(3.0, 0.0, 0.0, 1.0),
                CPoint::new(3.0, 0.0, 3.0, 1.0),
                CPoint::new(3.0, 0.0, 6.0, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        for same_bounds in [true, false] {
            let ts = vec![0.0, 0.2, 0.65, 1.0];
            let mut sections: Vec<_> = ts
                .iter()
                .enumerate()
                .map(|(index, &t)| {
                    let end = if index == 2 && !same_bounds {
                        1.0 + 5e-13
                    } else {
                        1.0
                    };
                    let left = rail.eval(t, Side::Left).unwrap();
                    let right = right.eval(t, Side::Left).unwrap();
                    Curve::new(
                        vec![
                            CPoint::new(left.x, left.y, left.z, NOW),
                            CPoint::new(1.0, 0.5, right.z, NOW),
                            CPoint::new(2.0, -0.3, right.z, NOW),
                            CPoint::new(right.x, right.y, right.z, NOW),
                        ],
                        2,
                        vec![0.0, 0.0, 0.0, 0.5 * end, end, end, end],
                    )
                    .unwrap()
                })
                .collect();
            let original = sections.clone();
            let mut opt = SkinBoundaryOptions {
                rail: Some([Some(rail.clone()), Some(right.clone())]),
                ts: Some(ts.clone()),
                dir: Direction::U,
                deg: 3,
                cmp: same_bounds,
                ..SkinBoundaryOptions::default()
            };
            let mut maps: Vec<_> = sections
                .iter()
                .map(|c| Some(KnotMap::identity(c.knots())))
                .collect();
            let skin = create_skin_srf_boundary_continuity_mapped(
                &mut sections,
                &mut opt,
                Some(&mut maps),
            )
            .unwrap();
            for t in [0.0, 0.35, 0.8, 1.0] {
                for (v, rail) in [(0.0, &rail), (1.0, &right)] {
                    let actual = skin.eval(t, v, Side::Left, Side::Left).unwrap();
                    let expected = rail.eval(t, Side::Left).unwrap();
                    assert!((actual - expected).length() < 1e-9);
                }
            }
            for (&t, (source, map)) in ts.iter().zip(original.iter().zip(&maps)) {
                // The positive projective parameter change matches the endpoint
                // weight of the left rail and leaves the right endpoint at 1.
                let left_weight = 1.0 + 2.0 * t * (1.0 - t) * (w - 1.0);
                let end_scale = left_weight.sqrt().recip();
                let (_, end) = source.param_bounds();
                for s in [0.25, 0.5, 0.75] {
                    let v = s / (end_scale + (1.0 - end_scale) * s);
                    let actual = skin.eval(t, v, Side::Left, Side::Left).unwrap();
                    let expected = source.eval(s * end, Side::Left).unwrap();
                    assert!(
                        (actual - expected).length() < 1e-9,
                        "({t}, {v}) measured {actual:?}, expected {expected:?}"
                    );
                }
                let mapped = map.as_ref().unwrap().get(0.5 * end).unwrap();
                assert!((mapped - 1.0 / (1.0 + end_scale)).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn rejects_bad_input() {
        let mut cs = sections();
        let rail = Curve::new(
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 0.0, 6.0, NOW),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let mut opt = SkinBoundaryOptions {
            rail: Some([Some(rail), None]),
            deg: 1,
            ..SkinBoundaryOptions::default()
        };
        let e = create_skin_srf_boundary_continuity(&mut cs, &mut opt).unwrap_err();
        assert!(matches!(e.nurbs_failure(), Some(NurbsFailure::Input)));
        let mut opt = SkinBoundaryOptions {
            deg: 5,
            ..SkinBoundaryOptions::default()
        };
        assert!(create_skin_srf_boundary_continuity(&mut cs, &mut opt).is_err());
        assert!(create_skin_srf_boundary_continuity(&mut [], &mut opt).is_err());
        assert_eq!(BoundaryContinuity::from_flag(7), BoundaryContinuity::G1);
        assert_eq!(BoundaryContinuity::C1.flag(), 1);
    }

    /// Two rational sections with the same Euclidean control polygon but different relative
    /// weights have distinct curve shapes, so skinning must produce distinct, strictly increasing
    /// section parameters and remain invariant under rigid translations (#33625).
    #[test]
    fn issue_33625_skin_distinguishes_relative_weights_and_is_translation_invariant() {
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let make_curve = |pts: [Vec3; 3], ws: [f64; 3], shift: Vec3| -> Curve {
            let cpts = pts
                .into_iter()
                .zip(ws)
                .map(|(p, w)| CPoint::weighted(p + shift, w))
                .collect();
            Curve::new(cpts, 2, knots.clone()).unwrap()
        };
        let poly0 = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ];
        let poly2 = [
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(2.0, 0.0, 1.0),
        ];

        let mut base_cs = vec![
            make_curve(poly0, [1.0, 1.0, 1.0], Vec3::ZERO),
            make_curve(poly0, [1.0, 2.0, 1.0], Vec3::ZERO),
            make_curve(poly2, [1.0, 1.0, 1.0], Vec3::ZERO),
        ];
        let mut base_opt = SkinBoundaryOptions {
            deg: 2,
            cmp: true,
            ..SkinBoundaryOptions::default()
        };
        let base_grid = skin_sample_grid(&base_cs).unwrap().unwrap();
        let base_ts = interp_params(&base_grid, ParamMethod::ChordLength, DataDir::U).unwrap();
        assert_eq!(base_ts.len(), 3);
        assert!(
            base_ts[0] < base_ts[1] && base_ts[1] < base_ts[2],
            "{base_ts:?}"
        );

        let base_srf = create_skin_srf_boundary_continuity(&mut base_cs, &mut base_opt).unwrap();
        // Middle section curve at v = 0.5 evaluates to (1, 2/3, 0), distinct from (1, 1/2, 0).
        let mid_pt = base_srf
            .eval(base_ts[1], 0.5, Side::Left, Side::Left)
            .unwrap();
        assert!(
            (mid_pt - Vec3::new(1.0, 2.0 / 3.0, 0.0)).length() < 1e-10,
            "mid_pt={mid_pt:?}"
        );

        // Per-section uniform weight rescaling preserves the curve geometry, so section
        // parameters remain identical even under translation.
        let shift = Vec3::new(500.0, -300.0, 1000.0);
        let rescaled_one_cs = vec![
            make_curve(poly0, [1.0, 1.0, 1.0], shift),
            make_curve(poly0, [3.5, 7.0, 3.5], shift),
            make_curve(poly2, [1.0, 1.0, 1.0], shift),
        ];
        let rescaled_grid = skin_sample_grid(&rescaled_one_cs).unwrap().unwrap();
        let rescaled_ts =
            interp_params(&rescaled_grid, ParamMethod::ChordLength, DataDir::U).unwrap();
        for (a, b) in base_ts.iter().zip(&rescaled_ts) {
            assert!(
                (a - b).abs() < 1e-12,
                "base={base_ts:?} rescaled={rescaled_ts:?}"
            );
        }

        // Translating all sections must produce the exact same section parameters and the
        // translated surface.
        let mut shifted_cs = vec![
            make_curve(poly0, [1.0, 1.0, 1.0], shift),
            make_curve(poly0, [1.0, 2.0, 1.0], shift),
            make_curve(poly2, [1.0, 1.0, 1.0], shift),
        ];
        let shifted_grid = skin_sample_grid(&shifted_cs).unwrap().unwrap();
        let shifted_ts =
            interp_params(&shifted_grid, ParamMethod::ChordLength, DataDir::U).unwrap();
        for (a, b) in base_ts.iter().zip(&shifted_ts) {
            assert!(
                (a - b).abs() < 1e-12,
                "base={base_ts:?} shifted={shifted_ts:?}"
            );
        }
        let mut shifted_opt = SkinBoundaryOptions {
            deg: 2,
            cmp: true,
            ..SkinBoundaryOptions::default()
        };
        let shifted_srf =
            create_skin_srf_boundary_continuity(&mut shifted_cs, &mut shifted_opt).unwrap();
        for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let su = if u == 0.0 { Side::Right } else { Side::Left };
            for v in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let sv = if v == 0.0 { Side::Right } else { Side::Left };
                let p0 = base_srf.eval(u, v, su, sv).unwrap();
                let p1 = shifted_srf.eval(u, v, su, sv).unwrap();
                assert!(
                    ((p1 - shift) - p0).length() < 1e-10,
                    "({u},{v}): p0={p0:?} p1-shift={:?}",
                    p1 - shift
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
