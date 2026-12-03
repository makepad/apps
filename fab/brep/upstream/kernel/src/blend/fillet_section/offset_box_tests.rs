
    use super::*;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as NlSurface;

    #[test]
    fn offset_partials_enclose_exact_curved_offset_up_to_second_order() {
        // S(u, v) = (u, v, 0.5 u^2) on [0, 1]^2, offset by d = 0.4.
        let srf_cpts = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(0.5, 0.0, 0.0, NOW),
                CPoint::new(0.5, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(1.0, 0.0, 0.5, NOW),
                CPoint::new(1.0, 1.0, 0.5, NOW),
            ],
        ];
        let nl = NlSurface::new(
            srf_cpts,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let bs = BSplineSurface::from_nurb(nl, false);
        let net = Nurbs::of(&bs).unwrap();
        let d = 0.4_f64;
        let d_ivl = Ivl::from(d);

        // Point-interval enclosure at (0.5, 0.5) must hold the analytic value tightly.
        let pt_enc = offset_partials_over_piece(&net, d_ivl, 2, 1, 0.5, 0.5, 0.5, 0.5, 2).unwrap();
        let u = 0.5_f64;
        let v = 0.5_f64;
        let s2 = 1.0 + u * u;
        let inv1 = 1.0 / s2.sqrt();
        let inv3 = inv1 / s2;
        let inv5 = inv3 / s2;
        let q_exact = [u - d * u * inv1, v, 0.5 * u * u + d * inv1];
        let qu_exact = [1.0 - d * inv3, 0.0, u - d * u * inv3];
        let qv_exact = [0.0, 1.0, 0.0];
        let quu_exact = [
            3.0 * d * u * inv5,
            0.0,
            1.0 - d * (1.0 - 2.0 * u * u) * inv5,
        ];

        let holds = |ivl: V3<Ivl>, ex: [f64; 3]| {
            ivl.x.lo <= ex[0]
                && ex[0] <= ivl.x.hi
                && ivl.y.lo <= ex[1]
                && ex[1] <= ivl.y.hi
                && ivl.z.lo <= ex[2]
                && ex[2] <= ivl.z.hi
        };
        assert!(holds(pt_enc.at(0, 0), q_exact));
        assert!(holds(pt_enc.at(1, 0), qu_exact));
        assert!(holds(pt_enc.at(0, 1), qv_exact));
        assert!(holds(pt_enc.at(2, 0), quu_exact));
        assert!(holds(pt_enc.at(1, 1), [0.0, 0.0, 0.0]));
        assert!(holds(pt_enc.at(0, 2), [0.0, 0.0, 0.0]));
        assert!(pt_enc.at(0, 0).x.hi - pt_enc.at(0, 0).x.lo < 1e-13);
        assert!(pt_enc.at(2, 0).z.hi - pt_enc.at(2, 0).z.lo < 1e-12);

        // Box enclosure over [0.2, 0.6] x [0.1, 0.9] must enclose every interior sample.
        let box_enc = offset_partials_over_piece(&net, d_ivl, 2, 1, 0.2, 0.6, 0.1, 0.9, 2).unwrap();
        for iu in 0..=4 {
            let us = 0.2 + 0.1 * f64::from(iu);
            let s2_s = 1.0 + us * us;
            let i1 = 1.0 / s2_s.sqrt();
            let i3 = i1 / s2_s;
            let i5 = i3 / s2_s;
            for iv in 0..=4 {
                let vs = 0.1 + 0.2 * f64::from(iv);
                assert!(holds(
                    box_enc.at(0, 0),
                    [us - d * us * i1, vs, 0.5 * us * us + d * i1],
                ));
                assert!(holds(
                    box_enc.at(1, 0),
                    [1.0 - d * i3, 0.0, us - d * us * i3]
                ));
                assert!(holds(
                    box_enc.at(2, 0),
                    [3.0 * d * us * i5, 0.0, 1.0 - d * (1.0 - 2.0 * us * us) * i5],
                ));
            }
        }
    }

    #[test]
    fn offset_crossed_knot_jumps_distinguish_g1_arc_knot_from_c0_crease() {
        // 1. Two-quadrant rational circular cylinder of radius 1 along z (double knot at u = 0.5):
        //    G^1 smooth across u = 0.5, so Q_after - Q_before is pure rounding (~1e-15).
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let cyl_row = |x: f64, y: f64, wt: f64| {
            vec![
                CPoint::new(x * wt, y * wt, 0.0, wt),
                CPoint::new(x * wt, y * wt, 1.0 * wt, wt),
            ]
        };
        let cyl_nl = NlSurface::new(
            vec![
                cyl_row(1.0, 0.0, 1.0),
                cyl_row(1.0, 1.0, w),
                cyl_row(0.0, 1.0, 1.0),
                cyl_row(-1.0, 1.0, w),
                cyl_row(-1.0, 0.0, 1.0),
            ],
            2,
            1,
            vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let cyl_net = Nurbs::of(&BSplineSurface::from_nurb(cyl_nl, false)).unwrap();
        let pu_cyl = [(0.45, 0.5, 2), (0.5, 0.55, 4)];
        let pv_pt = [(0.25, 0.25, 1)];
        let g1_jump =
            offset_crossed_knot_jumps(&cyl_net, Ivl::from(0.5), &pu_cyl, &pv_pt, true, true)
                .unwrap()
                .unwrap();
        assert!(g1_jump.x.mag() < 1e-13, "{g1_jump:?}");
        assert!(g1_jump.y.mag() < 1e-13, "{g1_jump:?}");
        assert!(g1_jump.z.mag() < 1e-13, "{g1_jump:?}");
        let pv_narrow = [(0.25, 0.25 + 1e-8, 1)];
        let g1_narrow =
            offset_crossed_knot_jumps(&cyl_net, Ivl::from(0.5), &pu_cyl, &pv_narrow, true, true)
                .unwrap()
                .unwrap();
        assert!(g1_narrow.x.mag() < 1e-6 && g1_narrow.y.mag() < 1e-6 && g1_narrow.z.mag() < 1e-6);

        // 2. Sharp 90-degree C^0 tent roof z = 0.5 - |u - 0.5| offset by d = 1.0:
        //    unit normal jumps from (-1/sqrt(2), 0, 1/sqrt(2)) to (+1/sqrt(2), 0, 1/sqrt(2)),
        //    so Q_x jumps by sqrt(2) even at a single transverse v point.
        let tent_nl = NlSurface::new(
            vec![
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(0.0, 1.0, 0.0, NOW),
                ],
                vec![
                    CPoint::new(0.5, 0.0, 0.5, NOW),
                    CPoint::new(0.5, 1.0, 0.5, NOW),
                ],
                vec![
                    CPoint::new(1.0, 0.0, 0.0, NOW),
                    CPoint::new(1.0, 1.0, 0.0, NOW),
                ],
            ],
            1,
            1,
            vec![0.0, 0.0, 0.5, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let tent_net = Nurbs::of(&BSplineSurface::from_nurb(tent_nl, false)).unwrap();
        let pu_tent = [(0.4, 0.5, 1), (0.5, 0.6, 2)];
        let c0_jump =
            offset_crossed_knot_jumps(&tent_net, Ivl::from(1.0), &pu_tent, &pv_pt, true, true)
                .unwrap()
                .unwrap();
        assert!(c0_jump.x.hi >= std::f64::consts::SQRT_2);
        assert!(offset_crossed_knot_jumps(
            &tent_net,
            Ivl::from(1.0),
            &pu_tent,
            &pv_pt,
            false,
            true
        )
        .unwrap()
        .is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
