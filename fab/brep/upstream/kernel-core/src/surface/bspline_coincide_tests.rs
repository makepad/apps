
    use super::*;
    use crate::math::det;
    use crate::nurbs::math::CPoint;

    /// Two bilinear sheets over the unit square with 300 u-spans (past the raw witness's 256
    /// knots): A flat at z = 0, B a zigzag whose interior rows stand at z = +-1, so their boxes
    /// overlap. At the probe (0.5, 0.5) A is at z = 0 and B is at z = +-1 (u = 0.5 is the knot
    /// of row 150, at +1), 1.0 apart against a tolerance of about 1e-6: the float probe excludes
    /// whole identity, and full coincidence is refused. A against itself has every probe pair at
    /// distance 0, so the probe excludes nothing and the exact path still certifies it.
    #[test]
    fn densely_knotted_sheets_apart_at_a_probe_are_not_whole_identity() {
        let n = 300;
        let mut uk = vec![0.0];
        uk.extend((0..=n).map(|i| i as f64 / n as f64));
        uk.push(1.0);
        let vk = vec![0.0, 0.0, 1.0, 1.0];
        let sheet = |z: &dyn Fn(usize) -> f64| {
            let rows = (0..=n)
                .map(|i| {
                    let x = i as f64 / n as f64;
                    vec![[x, 0.0, z(i)], [x, 1.0, z(i)]]
                })
                .collect();
            make_nurb(1, 1, uk.clone(), vk.clone(), rows)
        };
        let flat = sheet(&|_| 0.0);
        let zigzag = sheet(&|i| {
            if i == 0 || i == n {
                0.0
            } else if i % 2 == 0 {
                1.0
            } else {
                -1.0
            }
        });
        let (a, b) = (
            SurfaceNet::from_nurb(&flat).unwrap(),
            SurfaceNet::from_nurb(&zigzag).unwrap(),
        );
        let identity = AffineMap {
            swap_uv: false,
            au: 1.0,
            bu: 0.0,
            av: 1.0,
            bv: 0.0,
        };
        let pad = 1024.0 * f64::EPSILON;
        assert!(fp_map_has_point_mismatch(&a, &b, identity, pad));
        assert!(!fp_map_has_point_mismatch(&a, &a, identity, pad));
        assert_eq!(certify_nurbs_full_coincidence(&flat, &zigzag, true), None);
        assert_eq!(
            certify_nurbs_full_coincidence(&flat, &flat, true),
            Some(true)
        );
    }

    #[test]
    fn cached_proposal_boxes_preserve_affine_candidate_order() {
        let s = wavy_cubic_nurb();
        let a = SurfaceNet::from_nurb(&s).unwrap();
        let b = a.restrict_to_domain([0.125, 0.75, 1.125, 1.75]).unwrap();
        let prepare = |net: &SurfaceNet| {
            let mut boxes = Vec::new();
            let (hull, mag) = net_bounds_with(&net.pieces, |bx| boxes.push(bx)).unwrap();
            assert_eq!(net_bounds(&net.pieces), Some((hull, mag)));
            (boxes, mag)
        };
        let (box_a, mag_a) = prepare(&a);
        let (box_b, mag_b) = prepare(&b);
        let mag = mag_a.max(mag_b).max(1.0);
        let pad = 1024.0 * f64::EPSILON * mag;
        let original = propose_subpatch_maps(&a, &b, mag, pad, [None; 2]);
        let cached = propose_subpatch_maps(&a, &b, mag, pad, [Some(&box_a), Some(&box_b)]);
        assert!(
            !original.is_empty(),
            "the fixture must propose a subpatch map"
        );
        assert_eq!(original, cached);
    }

    #[test]
    fn axis_extraction_reuses_only_knot_fractions_not_homogeneous_error() {
        // Quadratic with a simple knot at 1/2. Inserting it once must blend
        // P1 and P2 into the shared tip of both spans at exactly 1/2.
        let k = [0., 0., 0., 0.5, 1., 1., 1.];
        let plan = AxisExtraction::new(&k, 2, 4).unwrap();
        let poles = vec![
            [0., 1., 0., 1.],
            [2., 2., 0., 2.],
            [6., 4., 0., 4.],
            [8., 8., 0., 8.],
        ];
        let a = plan.apply(poles.clone(), 0., 0., false).unwrap();
        let b = plan.apply(poles, 2., 3., false).unwrap();
        for row in [&a, &b] {
            assert_eq!(row.len(), 2);
            assert_eq!(row[0].points[2], [4., 3., 0., 3.]);
            assert_eq!(row[1].points[0], row[0].points[2]);
            assert_eq!(row[0].t1, row[1].t0);
        }
        assert!(a[0].err_xyz < b[0].err_xyz && a[0].err_w < b[0].err_w);
        assert!(b[0].err_xyz >= 2. && b[0].err_w >= 3.);
    }

    #[test]
    fn p8_deferred_prefix_preserves_first_success_boolean() {
        // Exhaust all 4-map sequences of None, Partial, Full and their legal
        // defer masks. An ordinary partial must veto any later full; an
        // earlier deferred partial must veto it upon the exact prefix replay.
        for code in 0usize..81 {
            let outcomes = [code % 3, code / 3 % 3, code / 9 % 3, code / 27 % 3];
            let original = outcomes.into_iter().find(|&v| v != 0) == Some(2);
            for mask in 0usize..16 {
                if outcomes
                    .iter()
                    .enumerate()
                    .any(|(i, &v)| v == 2 && (mask & (1 << i)) != 0)
                {
                    continue;
                }
                let mut deferred = Vec::new();
                let mut result = None;
                for (i, &v) in outcomes.iter().enumerate() {
                    if (mask & (1 << i)) != 0 {
                        deferred.push(v);
                    } else if v != 0 {
                        result = Some(p8_restore_prefix(v, v == 2, &deferred, |&v| {
                            (v != 0).then_some(v)
                        }));
                        break;
                    }
                }
                assert_eq!(result == Some(2), original, "code={code}, mask={mask}");
            }
        }
    }

    /// Builds a non-rational clamped B-spline surface from grid `pts[i][j]` (`nu x nv`).
    fn make_nurb(
        p: usize,
        q: usize,
        u_knots: Vec<f64>,
        v_knots: Vec<f64>,
        pts: Vec<Vec<[f64; 3]>>,
    ) -> NurbSurface {
        let net: Vec<Vec<CPoint>> = pts
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|[x, y, z]| CPoint { x, y, z, w: NOW })
                    .collect()
            })
            .collect();
        NurbSurface::new(net, p, q, u_knots, v_knots).unwrap()
    }

    /// Builds a rational clamped B-spline surface from Cartesian poles and positive weights.
    fn make_rat_nurb(
        p: usize,
        q: usize,
        u_knots: Vec<f64>,
        v_knots: Vec<f64>,
        pts: Vec<Vec<[f64; 3]>>,
        weights: Vec<Vec<f64>>,
    ) -> NurbSurface {
        let net: Vec<Vec<CPoint>> = pts
            .into_iter()
            .zip(weights)
            .map(|(prow, wrow)| {
                prow.into_iter()
                    .zip(wrow)
                    .map(|([x, y, z], w)| CPoint {
                        x: x * w,
                        y: y * w,
                        z: z * w,
                        w,
                    })
                    .collect()
            })
            .collect();
        NurbSurface::new(net, p, q, u_knots, v_knots).unwrap()
    }

    /// Two bicubic sheets with 40 x 4 spans that differ by about 1e-9 at every pole (two lofts
    /// through the same sections, built apart), and their exact check under the identity map.
    /// 1e-9 is inside the floating probe's tolerance, so no cell is ruled out before its exact
    /// restriction, and none is identical. Asked only whether every cell is identical
    /// (`base_coincidence_check`), the check stops at the first cell: one unit of exact work,
    /// where the partial-coincidence map restricts all 160. Against itself every cell is
    /// restricted and identical, and a cancelled caller gets `None` before any. A denser pair is
    /// rejected earlier still, by the exact point witness the boolean's question runs past the
    /// original knot bound.
    #[test]
    fn near_identical_many_span_sheets_stop_at_the_first_unequal_cell() {
        let clamped = |spans: usize| {
            let mut k = vec![0.0; 4];
            k.extend((1..spans).map(|i| i as f64 / spans as f64));
            k.extend([1.0; 4]);
            k
        };
        let sheet_of = |spans: usize, eps: f64| {
            let rows = (0..spans + 3)
                .map(|i| {
                    (0..7_u8)
                        .map(|j| {
                            let (x, y) = (i as f64, f64::from(j));
                            let z = 0.3 * x - 0.004 * x * x + 0.1 * y * y;
                            [x, y, z + eps * (1.0 + x + y) / 3.0]
                        })
                        .collect()
                })
                .collect();
            make_nurb(3, 3, clamped(spans), clamped(4), rows)
        };
        let (a, b) = (sheet_of(40, 0.0), sheet_of(40, 1e-9));
        let (na, nb) = (
            SurfaceNet::from_nurb(&a).unwrap(),
            SurfaceNet::from_nurb(&b).unwrap(),
        );
        let (ea, eb) = (
            ExactNet::from_surface_net(&na).unwrap(),
            ExactNet::from_surface_net(&nb).unwrap(),
        );
        let identity = ExactAffineMap::identity(false);
        let pad = 1024.0 * f64::EPSILON * 50.0;
        let spent = |b_fp: &SurfaceNet, b_ex: &ExactNet, stop: bool, cancel: bool| {
            let work = ExactWork {
                left: core::cell::Cell::new(MAX_EXACT_WORK),
                cancelled: &|| cancel,
            };
            let cert =
                exact_certify_with_map(&na, &ea, b_ex, &identity, Some((b_fp, pad)), &work, stop);
            (
                cert.map(|c| c.all_overlap_identical),
                MAX_EXACT_WORK - work.left.get(),
            )
        };
        assert_eq!(spent(&nb, &eb, true, false), (None, 1));
        assert_eq!(spent(&nb, &eb, false, false), (None, 160));
        assert_eq!(spent(&na, &ea, true, false), (Some(true), 160));
        assert_eq!(spent(&na, &ea, true, true), (None, 0));
        assert_eq!(certify_nurbs_full_coincidence(&a, &b, true), None);
        assert_eq!(certify_nurbs_full_coincidence(&a, &a, true), Some(true));

        // With 400 spans (411 knots, past the old 256-knot bound) the exact point witness still
        // runs, and it rejects the map before either net is decomposed exactly.
        let (a, b) = (sheet_of(400, 0.0), sheet_of(400, 1e-9));
        let (na, nb) = (
            SurfaceNet::from_nurb(&a).unwrap(),
            SurfaceNet::from_nurb(&b).unwrap(),
        );
        let (ra, rb) = (na.raw_net.as_ref().unwrap(), nb.raw_net.as_ref().unwrap());
        let dom = |d: [f64; 4]| d.map(|x| ExactRat::from_f64(x).unwrap());
        let witness = |max_knots| {
            raw_map_has_point_mismatch(
                ra,
                rb,
                &identity,
                &dom(na.domain),
                &dom(nb.domain),
                max_knots,
            )
        };
        assert_eq!(witness(MAX_RAW_WITNESS_KNOTS_BOOLEAN), Some(true));
        assert_eq!(witness(MAX_RAW_WITNESS_KNOTS), None);
        assert_eq!(
            certify_nurbs_full_coincidence_cancellable(&a, &b, true, &|| false),
            None
        );
    }

    /// Only the boolean's question (`BooleanQuestion`) is limited. A 40 x 4 span sheet against
    /// itself, with the structural shortcut off so the exact proof runs, needs 320 units of exact
    /// work (160 pieces decomposed per net) before its 160 cells. Asked as the boolean's question
    /// with a budget of 100 units it is not certified; asked by any other caller (surface
    /// intersection, Midsurface) it is certified as before, every cell identical.
    #[test]
    fn only_the_boolean_question_has_a_work_limit() {
        let mut knots = vec![0.0; 4];
        knots.extend((1..40).map(|i| f64::from(i) / 40.0));
        knots.extend([1.0; 4]);
        let rows = (0..43_u8)
            .map(|i| {
                (0..7_u8)
                    .map(|j| {
                        let (x, y) = (f64::from(i), f64::from(j));
                        [x, y, 0.3 * x - 0.004 * x * x + 0.1 * y * y]
                    })
                    .collect()
            })
            .collect();
        let v_knots = vec![0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0, 1.0];
        let net = SurfaceNet::from_nurb(&make_nurb(3, 3, knots, v_knots, rows)).unwrap();
        let limited = BooleanQuestion {
            cancelled: &|| false,
            budget: 100,
        };
        let ample = BooleanQuestion {
            cancelled: &|| false,
            budget: MAX_EXACT_WORK,
        };
        let ask = |question| {
            certify_bspline_coincidence_inner(&net, &net, false, Some(true), question)
                .map(|c| c.all_overlap_identical)
        };
        assert_eq!(ask(Some(&limited)), None);
        assert_eq!(ask(Some(&ample)), Some(true));
        assert_eq!(ask(None), Some(true));
        let unlimited =
            certify_bspline_coincidence_exact(&net, &net).map(|c| c.all_overlap_identical);
        assert_eq!(unlimited, Some(true));
    }

    fn wavy_cubic_nurb() -> NurbSurface {
        let u_knots = vec![0.0, 0.0, 0.0, 0.0, 0.25, 0.75, 1.0, 1.0, 1.0, 1.0];
        let v_knots = vec![1.0, 1.0, 1.0, 1.0, 1.5, 2.0, 2.0, 2.0, 2.0];
        let mut pts = Vec::new();
        for i in 0..6 {
            let mut row = Vec::new();
            let x = -10.0 + 4.0 * f64::from(i);
            for j in 0..5 {
                let y = -8.0 + 4.0 * f64::from(j);
                let z = 3.0
                    + 1.5 * det::sin(0.25 * x + 0.1 * y)
                    + 0.7 * det::cos(0.3 * y - 0.15 * x)
                    + 0.02 * x * y;
                row.push([x, y, z]);
            }
            pts.push(row);
        }
        make_nurb(3, 3, u_knots, v_knots, pts)
    }

    fn transform_nurb_dihedral(
        sur: &NurbSurface,
        swap_uv: bool,
        flip_u: bool,
        flip_v: bool,
        u_scale: f64,
        u_shift: f64,
        v_scale: f64,
        v_shift: f64,
    ) -> NurbSurface {
        let (p, q) = sur.degrees();
        let raw_net: Vec<Vec<CPoint>> = sur.rows().map(<[CPoint]>::to_vec).collect();
        let nu = raw_net.len();
        let nv = raw_net[0].len();
        let mut uk: Vec<f64> = sur.u_knots().to_vec();
        let mut vk: Vec<f64> = sur.v_knots().to_vec();
        let mut net = raw_net;
        if flip_u {
            net.reverse();
            uk = uk.into_iter().rev().map(|k| -k).collect();
        }
        if flip_v {
            for row in &mut net {
                row.reverse();
            }
            vk = vk.into_iter().rev().map(|k| -k).collect();
        }
        let (p, q, uk, vk, net) = if swap_uv {
            let mut t = vec![vec![CPoint::default(); nu]; nv];
            for i in 0..nu {
                for j in 0..nv {
                    t[j][i] = net[i][j];
                }
            }
            (q, p, vk, uk, t)
        } else {
            (p, q, uk, vk, net)
        };
        let uk: Vec<f64> = uk.into_iter().map(|k| k * u_scale + u_shift).collect();
        let vk: Vec<f64> = vk.into_iter().map(|k| k * v_scale + v_shift).collect();
        NurbSurface::new(net, p, q, uk, vk).unwrap()
    }

    #[test]
    fn all_eight_dihedral_orientations_and_affine_domains_certify_exact_identity() {
        let a = wavy_cubic_nurb();
        for swap_uv in [false, true] {
            for flip_u in [false, true] {
                for flip_v in [false, true] {
                    let b =
                        transform_nurb_dihedral(&a, swap_uv, flip_u, flip_v, 2.5, 3.0, 0.5, -7.0);
                    assert_eq!(
                        certify_nurbs_full_coincidence(&a, &b, true),
                        Some(true),
                        "failed for swap_uv={swap_uv} flip_u={flip_u} flip_v={flip_v}"
                    );
                    assert_eq!(
                        certify_nurbs_full_coincidence(&a, &b, false),
                        Some(true),
                        "partial failed for swap_uv={swap_uv} flip_u={flip_u} flip_v={flip_v}"
                    );
                }
            }
        }
    }

    #[test]
    fn rational_scaled_weights_degree_elevated_and_swapped_certifies_exact_identity() {
        // Exact dyadic rational bicubic (degree 3 -> 4 elevation uses exact 1/4, 2/4, 3/4).
        let u_knots = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        let v_knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let mut pts = Vec::new();
        let mut ws = Vec::new();
        for i in 0..5 {
            let mut prow = Vec::new();
            let mut wrow = Vec::new();
            for j in 0..4 {
                let x = f64::from(i) * 2.0;
                let y = f64::from(j) * 3.0;
                let z = 1.0 + 0.25 * (x - 2.0) * (x - 2.0) - 0.5 * y + 0.125 * x * y;
                prow.push([x, y, z]);
                wrow.push(0.75 + 0.25 * f64::from(i) + 0.125 * f64::from(j));
            }
            pts.push(prow);
            ws.push(wrow);
        }
        let a = make_rat_nurb(
            3,
            3,
            u_knots.clone(),
            v_knots.clone(),
            pts.clone(),
            ws.clone(),
        );
        // Scale all weights by exact dyadic 3.5, elevate u-degree 3->4, swap u<->v, flip u, remap knots.
        let ws_scaled: Vec<Vec<f64>> = ws
            .iter()
            .map(|r| r.iter().map(|&w| 3.5 * w).collect())
            .collect();
        let b_scaled = make_rat_nurb(3, 3, u_knots, v_knots, pts, ws_scaled);
        let b_elev = crate::nurbs::srf_tool::p2::elevate_degree(
            &b_scaled,
            1,
            crate::nurbs::srf_basic::Direction::U,
        )
        .unwrap();
        let b_swapped = transform_nurb_dihedral(&b_elev, true, true, false, 3.0, -2.0, 0.5, 4.0);
        assert_eq!(
            certify_nurbs_full_coincidence(&a, &b_swapped, true),
            Some(true)
        );
    }

    #[test]
    fn reparameterized_subpatch_certifies_via_stage2_and_not_whole_surface() {
        // 1. Dyadic sub-patch [0.0, 0.5] x [1.0, 1.5] on [0, 0.5, 1] x [1, 1.5, 2]:
        //    only inserts 0.5 and 1.5 (pure divisions by powers of 2 -> zero f64 rounding!),
        //    then applies dihedral swap/flip/affine remap -> Stage 2 ExactRat certifies!
        let u_knots = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        let v_knots = vec![1.0, 1.0, 1.0, 1.0, 1.5, 2.0, 2.0, 2.0, 2.0];
        let mut pts = Vec::new();
        for i in 0..5 {
            let mut row = Vec::new();
            let x = -8.0 + 4.0 * f64::from(i);
            for j in 0..5 {
                let y = -8.0 + 4.0 * f64::from(j);
                let z = 3.0 + 0.0625 * x * x - 0.03125 * y * y + 0.03125 * x * y;
                row.push([x, y, z]);
            }
            pts.push(row);
        }
        let a = make_nurb(3, 3, u_knots, v_knots, pts);
        let sub = crate::nurbs::srf_tool::p1::extract_patch(
            &a,
            crate::nurbs::geom::Rectangle {
                ul: 0.0,
                ur: 0.5,
                vb: 1.0,
                vt: 1.5,
            },
        )
        .unwrap();
        let sub_reparam = transform_nurb_dihedral(&sub, true, true, false, 1.0, 5.0, 2.0, -3.0);
        assert_eq!(
            certify_nurbs_full_coincidence(&a, &sub_reparam, false),
            Some(true)
        );
        // A proper sub-patch must NOT certify as `whole_surface == true`.
        assert_eq!(certify_nurbs_full_coincidence(&a, &sub_reparam, true), None);

        // 2. Non-dyadic knot vector [0, 0.25, 0.75, 1]: `extract_patch` divides by 0.75 (1/3),
        //    introducing ~1e-16 f64 rounding, so ExactRat Tier 1 correctly rejects exact identity
        //    while Tier 2 certifies within 1e-12!
        let u_nd = vec![0.0, 0.0, 0.0, 0.0, 0.25, 0.75, 1.0, 1.0, 1.0, 1.0];
        let v_nd = vec![1.0, 1.0, 1.0, 1.0, 1.5, 2.0, 2.0, 2.0, 2.0];
        let mut pts_nd = Vec::new();
        for i in 0..6 {
            let mut row = Vec::new();
            let x = -8.0 + 4.0 * f64::from(i);
            for j in 0..5 {
                let y = -8.0 + 4.0 * f64::from(j);
                let z = 3.0 + 0.0625 * x * x - 0.03125 * y * y + 0.03125 * x * y;
                row.push([x, y, z]);
            }
            pts_nd.push(row);
        }
        let a_nd = make_nurb(3, 3, u_nd, v_nd, pts_nd);
        let sub_nd = crate::nurbs::srf_tool::p1::extract_patch(
            &a_nd,
            crate::nurbs::geom::Rectangle {
                ul: 0.25,
                ur: 0.75,
                vb: 1.25,
                vt: 1.75,
            },
        )
        .unwrap();
        let sub_nd_reparam =
            transform_nurb_dihedral(&sub_nd, true, true, false, 1.0, 5.0, 2.0, -3.0);
        assert_eq!(
            certify_nurbs_full_coincidence(&a_nd, &sub_nd_reparam, false),
            None
        );
        let bound = certify_nurbs_within_tolerance(&a_nd, &sub_nd_reparam, 1e-12, false).unwrap();
        assert!(bound <= 1e-12, "expected tight Tier-2 bound, got {bound:e}");
    }

    #[test]
    fn partial_coincidence_c2_peel_fixture_preserves_peel_line_and_rejects_full_coincidence() {
        // S1(u, v) = (u, v, 0.2 u^3 - 0.1 u v + 0.15 v^3) on [0, 1]^2
        // S2(u, v) = S1(u, v) + (0, 0, (u - 0.5)_+^3) on [0, 1]^2 (C^2 peel at u = 0.5).
        // Represent both on exact clamped cubic knot vector [0,0,0,0, 0.5, 1,1,1,1] in u and
        // [0,0,0,0, 1,1,1,1] in v. Note on [0, 0.5] and [0.5, 1]:
        //   (u - 0.5)_+^3 has B-spline coefficient 0 on all basis functions except the last one
        //   (i = 4, Greville = 1.0), where N_{4,3}(u) = ((u - 0.5)/0.5)^3 = 8 (u - 0.5)_+^3!
        //   So adding +0.125 to z of control row i = 4 gives EXACTLY (u - 0.5)_+^3!
        let uk = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        let vk = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        // Greville abscissae for uk: [0, 1/6, 1/2, 5/6, 1], for vk: [0, 1/3, 2/3, 1].
        let gu = [0.0, 1.0 / 6.0, 0.5, 5.0 / 6.0, 1.0];
        let gv = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
        let mut pts1 = Vec::new();
        for &u in &gu {
            let mut row = Vec::new();
            for &v in &gv {
                let z = 0.2 * u * u * u - 0.1 * u * v + 0.15 * v * v * v;
                row.push([u, v, z]);
            }
            pts1.push(row);
        }
        let mut pts2 = pts1.clone();
        for p in &mut pts2[4] {
            p[2] += 0.125; // Exact + (u - 0.5)_+^3!
        }
        let s1 = make_nurb(3, 3, uk.clone(), vk.clone(), pts1);
        let s2 = make_nurb(3, 3, uk, vk, pts2);
        let net1 = SurfaceNet::from_nurb(&s1).unwrap();
        let net2 = SurfaceNet::from_nurb(&s2).unwrap();

        // Must NOT qualify as full coincidence (neither exact nor tolerance).
        assert_eq!(certify_nurbs_full_coincidence(&s1, &s2, false), None);
        assert_eq!(certify_nurbs_within_tolerance(&s1, &s2, 1e-5, false), None);

        // Partial coincidence certifies [0, 0.5] Identical and [0.5, 1] GraphPeelApart!
        let cert = certify_bspline_coincidence(&net1, &net2).unwrap();
        assert!(!cert.all_overlap_identical);
        assert!(cert.all_overlap_resolved);
        assert!(cert.fully_resolved());
        assert_eq!(cert.cells.len(), 2);
        assert_eq!(cert.cells[0], vec![CellVerdict::Identical]);
        assert_eq!(cert.cells[1], vec![CellVerdict::GraphPeelApart]);

        let segs = cert.boundary_segments();
        assert_eq!(segs.len(), 4);
        // Must contain the exact peel line u = 0.5 running from (0.5, 0.0) to (0.5, 1.0).
        assert!(segs.iter().any(|s| {
            (s.start.0 - 0.5).abs() < 1e-12
                && (s.end.0 - 0.5).abs() < 1e-12
                && (s.start.1 - 0.0).abs() < 1e-12
                && (s.end.1 - 1.0).abs() < 1e-12
        }));
    }

    #[test]
    fn interior_exact_overlap_survives_different_face_corners() {
        // A and B disagree at all four face corners, but agree exactly on the
        // middle span [1/4, 3/4]. Rejecting each nonmatching span must not
        // reject the candidate map or omit either of the two peel proofs.
        let u = [0.0, 0.25, 0.75, 1.0];
        let uk = vec![0.0, 0.0, 0.25, 0.75, 1.0, 1.0];
        let vk = vec![0.0, 0.0, 1.0, 1.0];
        let make = |z: [f64; 4]| {
            let rows = u
                .into_iter()
                .zip(z)
                .map(|(x, h)| vec![[x, 0.0, h], [x, 1.0, h]])
                .collect();
            make_nurb(1, 1, uk.clone(), vk.clone(), rows)
        };
        let a = SurfaceNet::from_nurb(&make([0.0; 4])).unwrap();
        let b = SurfaceNet::from_nurb(&make([1.0, 0.0, 0.0, 1.0])).unwrap();
        let cert = certify_bspline_coincidence_exact(&a, &b).unwrap();
        assert!(cert.fully_resolved());
        assert_eq!(
            cert.cells,
            [
                vec![CellVerdict::GraphPeelApart],
                vec![CellVerdict::Identical],
                vec![CellVerdict::GraphPeelApart],
            ]
        );
    }

    #[test]
    fn adversarial_interior_unsampled_bump_and_proximity_are_not_exact_identity() {
        // 1. Interior spline bump: 7x7 bicubic net, identical on all 4 boundaries, center pole
        //    (3, 3) bumped by 5e-5 (above tol = 1e-5). Every span of the 4x4 grid lies inside the
        //    support of N_{3,3}(u) N_{3,3}(v), so ZERO spans coincide.
        let uk = vec![0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0, 1.0];
        let vk = uk.clone();
        let mut pts_a = Vec::new();
        for i in 0..7 {
            let mut row = Vec::new();
            let u = f64::from(i) / 6.0;
            for j in 0..7 {
                let v = f64::from(j) / 6.0;
                row.push([u, v, 0.1 * det::sin(3.0 * u) * det::cos(3.0 * v)]);
            }
            pts_a.push(row);
        }
        let mut pts_b = pts_a.clone();
        pts_b[3][3][2] += 1e-3;
        let sa = make_nurb(3, 3, uk.clone(), vk.clone(), pts_a);
        let sb = make_nurb(3, 3, uk, vk, pts_b);
        let net_a = SurfaceNet::from_nurb(&sa).unwrap();
        let net_b = SurfaceNet::from_nurb(&sb).unwrap();
        assert!(certify_bspline_coincidence(&net_a, &net_b).is_none());
        // Peak bump is ~(4/6)^2 * 1e-3 ~ 4.4e-4 > tol = 1e-5 -> certified proximity MUST reject!
        assert!(certify_nurbs_within_tolerance(&sa, &sb, 1e-5, true).is_none());
        assert!(certify_nurbs_within_tolerance(&sa, &sb, 1e-5, false).is_none());

        // 2. Proximity counterexample: Delta(u, v) = eps * (1 - u^2) * (1 - v^2) on [-1, 1]^2
        //    with eps = 0.5 * tol (tol = 1e-5 => sup |Delta| = 5e-6).
        //    Exact quadratic Bernstein form of (1 - u^2) on [-1, 1] has coefficients [0, 2, 0].
        let qk = vec![-1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
        let eps = 0.5e-5;
        let bu = [0.0, 2.0, 0.0];
        let bv = [0.0, 2.0, 0.0];
        let mut q_a = Vec::new();
        let mut q_b = Vec::new();
        for (i, &bui) in bu.iter().enumerate() {
            let mut ra = Vec::new();
            let mut rb = Vec::new();
            let x = -1.0 + (i as f64);
            for (j, &bvj) in bv.iter().enumerate() {
                let y = -1.0 + (j as f64);
                let z = 0.1 * x * y;
                ra.push([x, y, z]);
                rb.push([x, y, z + eps * bui * bvj]);
            }
            q_a.push(ra);
            q_b.push(rb);
        }
        let qa = make_nurb(2, 2, qk.clone(), qk.clone(), q_a);
        let qb = make_nurb(2, 2, qk.clone(), qk, q_b);
        let nqa = SurfaceNet::from_nurb(&qa).unwrap();
        let nqb = SurfaceNet::from_nurb(&qb).unwrap();
        // Exact identity MUST reject (Delta != 0)!
        assert!(certify_bspline_coincidence(&nqa, &nqb).is_none());
        assert!(certify_nurbs_full_coincidence(&qa, &qb, false).is_none());
        // Separate tolerance-proximity certifier accepts at tol = 1e-5 (true sup = 5e-6) and
        // rejects at tol = 4e-6 (< 5e-6)!
        let bound = certify_nurbs_within_tolerance(&qa, &qb, 1e-5, true).unwrap();
        assert!(
            (0.49e-5..=1e-5).contains(&bound),
            "expected tight upper bound in [5e-6, 1e-5], got {bound:e}"
        );
        assert!(certify_nurbs_within_tolerance(&qa, &qb, 4e-6, true).is_none());
    }

    #[test]
    fn base_coincidence_check_preserves_distance_contract_and_rejects_nonpositive_weights() {
        use crate::kernel::Kernel;
        use crate::nurbs::b_spline_surface::BSplineSurface;

        let k = Kernel::default();
        let a = wavy_cubic_nurb();
        let b = transform_nurb_dihedral(&a, true, true, false, 1.5, -2.0, 0.75, 4.0);
        let sa = Surface::from(BSplineSurface::from_nurb(a.clone(), false));
        let sb = Surface::from(BSplineSurface::from_nurb(b, false));
        assert!(is_exact_bspline_definition(&sa));
        assert!(is_exact_bspline_definition(&sb));

        // The exact witness sets the distance for a whole check, but overlap mode
        // keeps the existing unmeasured-distance sentinel.
        let c_whole = sa.base_coincidence_check(&k, &sb, 1e-5, true).unwrap();
        assert!(c_whole.are_coincident);
        assert_eq!(c_whole.max_distance, 0.0);

        let c_overlap = sa.base_coincidence_check(&k, &sb, 1e-5, false).unwrap();
        assert!(c_overlap.are_coincident);
        assert_eq!(c_overlap.max_distance, crate::math::BIG_DOUBLE);

        // Non-positive weight must be rejected by exact certification.
        let uk = vec![0.0, 0.0, 1.0, 1.0];
        let vk = vec![0.0, 0.0, 1.0, 1.0];
        let net_bad = vec![
            vec![
                CPoint {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    w: 1.0,
                },
                CPoint {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                    w: -0.5,
                },
            ],
            vec![
                CPoint {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                    w: 1.0,
                },
                CPoint {
                    x: 1.0,
                    y: 1.0,
                    z: 0.0,
                    w: 1.0,
                },
            ],
        ];
        if let Ok(bad_nurb) = NurbSurface::new(net_bad, 1, 1, uk, vk) {
            assert!(SurfaceNet::from_nurb(&bad_nurb).is_none());
        }
    }

    #[test]
    fn bernstein_ratios_enclose_exact_high_degree_coefficients() {
        let rows = pascal_u128(62).unwrap();
        let ratios = bern_product_ratios(31, 31).unwrap();
        for i in 0..=31 {
            for j in 0..=31 {
                let num = ExactRat::from_u128(rows[31][i] * rows[31][j]);
                let den = ExactRat::from_u128(rows[62][i + j]);
                let enclosure = ratios[i * 32 + j].bound;
                let lo = ExactRat::from_f64(enclosure.lo).unwrap().mul(&den).unwrap();
                let hi = ExactRat::from_f64(enclosure.hi).unwrap().mul(&den).unwrap();
                assert!(num.sub(&lo).unwrap().signum() >= 0);
                assert!(hi.sub(&num).unwrap().signum() >= 0);
            }
        }
    }

    /// A small floating-point bound does not certify exact coincidence.
    /// - Fast path: `A_ij = (1000 + i, j, 0)` vs `B = A + (2^-38, 0, 0)` -> REJECTED.
    /// - General path: `A = (16384 + 3u, 3v, 0)` deg (1,1) vs `B = A + (2^-30, 0, 0)` deg (3,3) -> REJECTED.
    /// - Extreme gauges: identical bilinear patches with weights `2^600` and `2^-600` -> CERTIFIED!
    #[test]
    fn p0_tier1_exact_identity_and_extreme_gauges() {
        let k1 = vec![0.0, 0.0, 1.0, 1.0];
        let shift_38 = det::powi(2.0, -38);
        let pts_a1 = vec![
            vec![[1000.0, 0.0, 0.0], [1000.0, 1.0, 0.0]],
            vec![[1001.0, 0.0, 0.0], [1001.0, 1.0, 0.0]],
        ];
        let pts_b1 = vec![
            vec![[1000.0 + shift_38, 0.0, 0.0], [1000.0 + shift_38, 1.0, 0.0]],
            vec![[1001.0 + shift_38, 0.0, 0.0], [1001.0 + shift_38, 1.0, 0.0]],
        ];
        let a1 = make_nurb(1, 1, k1.clone(), k1.clone(), pts_a1);
        let b1 = make_nurb(1, 1, k1.clone(), k1.clone(), pts_b1);
        assert_eq!(certify_nurbs_full_coincidence(&a1, &b1, true), None);
        assert_eq!(certify_nurbs_full_coincidence(&a1, &b1, false), None);

        // General path: deg (1,1) vs deg (3,3) shifted by 2^-30 at x = 16384.
        let shift_30 = det::powi(2.0, -30);
        let a2 = make_nurb(
            1,
            1,
            k1.clone(),
            k1.clone(),
            vec![
                vec![[16384.0, 0.0, 0.0], [16384.0, 3.0, 0.0]],
                vec![[16387.0, 0.0, 0.0], [16387.0, 3.0, 0.0]],
            ],
        );
        let k3 = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let pts_b2: Vec<Vec<[f64; 3]>> = (0..4)
            .map(|i| {
                (0..4)
                    .map(|j| [16384.0 + f64::from(i) + shift_30, f64::from(j), 0.0])
                    .collect()
            })
            .collect();
        let b2 = make_nurb(3, 3, k3.clone(), k3, pts_b2);
        assert_eq!(certify_nurbs_full_coincidence(&a2, &b2, true), None);
        assert_eq!(certify_nurbs_full_coincidence(&a2, &b2, false), None);

        // Extreme homogeneous gauges 2^600 and 2^-600 on identical bilinear patches.
        for exp in [600_i32, -600_i32] {
            let g = det::powi(2.0, exp);
            let pts = vec![
                vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
                vec![[2.0, 0.0, 0.0], [2.0, 1.0, 0.0]],
            ];
            let ws = vec![vec![g, g], vec![g, g]];
            let sa = make_rat_nurb(1, 1, k1.clone(), k1.clone(), pts.clone(), ws.clone());
            let sb = make_rat_nurb(1, 1, k1.clone(), k1.clone(), pts, ws);
            assert_eq!(
                certify_nurbs_full_coincidence(&sa, &sb, true),
                Some(true),
                "identical bilinear patches with gauge 2^{exp} must certify exact identity"
            );
        }
    }

    /// Doot Round 7b P0 #2:
    /// - C^2 peel with tiny offset `-2^-42` on `u <= 0` and `-2^-42 + 2^-30 u^3` on `u >= 0`
    ///   (real crossing at `u = 1/16`) MUST NOT certify either identical or `GraphPeelApart`.
    /// - Overhang fixture `A = (1024 + u, v, 0)` on `[0, 1]` vs `B = (1024 + u - 2^-38, v, 0)`
    ///   peeling with `z = (u - 1)(u - 1 - 2^-39)` on `[1, 1.5]` (crossing at `u_B = 1 + 2^-39`)
    ///   MUST NOT certify exact identity or global projection.
    #[test]
    fn p0_peel_and_overhang_crossings_are_never_lost() {
        // 1. C^2 peel counterexample.
        let uk = vec![-1.0, -1.0, -1.0, -1.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let vk = vec![0.0, 0.0, 1.0, 1.0];
        let gu = [-1.0, -2.0 / 3.0, 0.0, 2.0 / 3.0, 1.0];
        let delta = det::powi(2.0, -42);
        let k_peel = det::powi(2.0, -30);
        let mut pts_a = Vec::new();
        let mut pts_b = Vec::new();
        for (i, &u) in gu.iter().enumerate() {
            let x = 1024.0 + 3.0 * u;
            let zb = if i == 4 { -delta + k_peel } else { -delta };
            pts_a.push(vec![[x, 0.0, 0.0], [x, 1.0, 0.0]]);
            pts_b.push(vec![[x, 0.0, zb], [x, 1.0, zb]]);
        }
        let sa = make_nurb(3, 1, uk.clone(), vk.clone(), pts_a);
        let sb = make_nurb(3, 1, uk, vk.clone(), pts_b);
        let na = SurfaceNet::from_nurb(&sa).unwrap();
        let nb = SurfaceNet::from_nurb(&sb).unwrap();
        assert!(
            certify_bspline_coincidence(&na, &nb).is_none(),
            "offset C^2 peel with crossing at u=1/16 must NEVER certify exact coincidence"
        );

        // 2. Overhang fixture.
        let d_oh = det::powi(2.0, -38);
        let ka = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let pa = vec![
            vec![[1024.0, 0.0, 0.0], [1024.0, 1.0, 0.0]],
            vec![[1024.5, 0.0, 0.0], [1024.5, 1.0, 0.0]],
            vec![[1025.0, 0.0, 0.0], [1025.0, 1.0, 0.0]],
        ];
        // B on [0.5, 1.5] with double knot at 1.0: spans [0.5, 1.0] (z = 0) and [1.0, 1.5]
        // (z = (u - 1)(u - 1 - d_oh/2), Bernstein coeffs on [1, 1.5] are [0, -0.125*d_oh, 0.25*(1 - d_oh)]).
        let kb = vec![0.5, 0.5, 0.5, 1.0, 1.0, 1.5, 1.5, 1.5];
        let pb = vec![
            vec![[1024.5 - d_oh, 0.0, 0.0], [1024.5 - d_oh, 1.0, 0.0]],
            vec![[1024.75 - d_oh, 0.0, 0.0], [1024.75 - d_oh, 1.0, 0.0]],
            vec![[1025.0 - d_oh, 0.0, 0.0], [1025.0 - d_oh, 1.0, 0.0]],
            vec![
                [1025.25 - d_oh, 0.0, -0.125 * d_oh],
                [1025.25 - d_oh, 1.0, -0.125 * d_oh],
            ],
            vec![
                [1025.5 - d_oh, 0.0, 0.25 * (1.0 - d_oh)],
                [1025.5 - d_oh, 1.0, 0.25 * (1.0 - d_oh)],
            ],
        ];
        let oa = make_nurb(2, 1, ka, vk.clone(), pa);
        let ob = make_nurb(2, 1, kb, vk.clone(), pb);
        let noa = SurfaceNet::from_nurb(&oa).unwrap();
        let nob = SurfaceNet::from_nurb(&ob).unwrap();
        // ExactRat discovers the exact shifted map `u' = u + d_oh` where `[0.5 - d_oh, 1 - d_oh]`
        // genuinely coincides AND `[1 - d_oh, 1]` contains the crossing at `u_B = 1 + d_oh/2`, so
        // `[1 - d_oh, 1]` MUST be marked `Unresolved` (NEVER `Identical` or `GraphPeelApart`,
        // NEVER `fully_resolved()`!).
        if let Some(cert) = certify_bspline_coincidence(&noa, &nob) {
            assert!(
                !cert.all_overlap_identical && !cert.all_overlap_resolved && !cert.fully_resolved(),
                "crossing cell [1 - d_oh, 1] must remain Unresolved, never resolved!"
            );
            assert!(
                cert.cells
                    .iter()
                    .flatten()
                    .any(|&v| v == CellVerdict::Unresolved),
                "must explicitly report the Unresolved cell containing u_B = 1 + delta/2"
            );
        }

        // 3. Self-folding overhang: B matches A on [0, 1] and folds back over A on [1, 2]
        //    (`x = 1 - (u - 1)^2`, `z = (u - 1)(u - 1.5)`), crossing A at `(0.75, v, 0)`.
        //    Overhangs are NOT disjoint and projection is NOT univalent -> must NEVER resolve!
        let kf_a = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let pf_a = vec![
            vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            vec![[0.5, 0.0, 0.0], [0.5, 1.0, 0.0]],
            vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
        ];
        let kf_b = vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        let pf_b = vec![
            vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            vec![[0.5, 0.0, 0.0], [0.5, 1.0, 0.0]],
            vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            vec![[1.0, 0.0, -0.25], [1.0, 1.0, -0.25]],
            vec![[0.0, 0.0, 0.5], [0.0, 1.0, 0.5]],
        ];
        let fa = make_nurb(2, 1, kf_a, vk.clone(), pf_a);
        let fb = make_nurb(2, 1, kf_b, vk, pf_b);
        let nfa = SurfaceNet::from_nurb(&fa).unwrap();
        let nfb = SurfaceNet::from_nurb(&fb).unwrap();
        if let Some(cert) = certify_bspline_coincidence(&nfa, &nfb) {
            assert!(
                !cert.overhangs_disjoint && !cert.has_global_projection && !cert.fully_resolved(),
                "self-folding overhang crossing A must NEVER certify overhangs_disjoint or global projection"
            );
        }
    }

    #[test]
    fn rounded_restriction_cannot_certify_exact_coincidence() {
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        let plane = |tilt: f64| {
            make_nurb(
                1,
                1,
                knots.clone(),
                knots.clone(),
                vec![
                    vec![[0.0, 0.0, 1.0], [0.0, 1.0, 1.0]],
                    vec![[1.0, 0.0, 1.0 + tilt], [1.0, 1.0, 1.0 + tilt]],
                ],
            )
        };
        let a = SurfaceNet::from_nurb(&plane(0.0)).unwrap();
        let b = SurfaceNet::from_nurb(&plane(f64::EPSILON)).unwrap();
        let domain = [0.0, 0.25, 0.0, 1.0];
        let a = a.restrict_to_domain(domain).unwrap();
        let b = b.restrict_to_domain(domain).unwrap();
        // These stored poles are identical after floating-point restriction, but the
        // defining planes are separated by exactly 2^-55 at u=1/8.
        assert_eq!(a.pieces[0].c, b.pieces[0].c);
        assert!(a.pieces[0].err_xyz > 0.0 && b.pieces[0].err_xyz > 0.0);
        assert!(certify_bspline_coincidence(&a, &b).is_none());
        assert!(certify_bspline_coincidence_exact(&a, &b).is_none());
        assert!(!exact_bezier_identical(&a.pieces[0], &b.pieces[0]));

        // Independently exercise the path with no retained source and with either
        // component of the rounding bound nonzero.
        let exact = SurfaceNet::from_nurb(&plane(0.0)).unwrap();
        let mut clean_cell = exact.pieces[0].clone();
        clean_cell.err_xyz = 0.0;
        clean_cell.err_w = 0.0;
        let as_net = |cell: BezCell| {
            SurfaceNet::from_pieces(
                1,
                1,
                knots.clone(),
                knots.clone(),
                [0.0, 1.0, 0.0, 1.0],
                vec![cell],
            )
            .unwrap()
        };
        // With no de Casteljau split, a proper clipped range must not just
        // relabel the unchanged poles as exact at the new endpoints.
        let mut relabeled = clean_cell.clone();
        relabeled.u0 = -1.0;
        let hi = 1.0 - f64::EPSILON / 2.0;
        assert!(restrict_cell(&relabeled, -1.0, hi, 0.0, 1.0).is_none());

        let clean_net = as_net(clean_cell.clone());
        assert!(exact_bezier_identical(&clean_cell, &clean_cell));
        assert!(certify_bspline_coincidence_exact(&clean_net, &clean_net).is_some());
        for (xyz, weight) in [(f64::EPSILON, 0.0), (0.0, f64::EPSILON)] {
            let mut uncertain = clean_cell.clone();
            uncertain.err_xyz = xyz;
            uncertain.err_w = weight;
            assert!(!exact_bezier_identical(&clean_cell, &uncertain));
            let net = as_net(uncertain);
            assert!(certify_bspline_coincidence(&clean_net, &net).is_none());
            assert!(certify_bspline_coincidence_exact(&clean_net, &net).is_none());
        }

        // A real clone, including a second restriction, retains the exact source
        // and is still certifiable despite positive floating-point error bounds.
        let inner = [0.0625, 0.2, 0.25, 0.75];
        let twice = a.restrict_to_domain(inner).unwrap();
        let once = exact.restrict_to_domain(inner).unwrap();
        assert!(certify_bspline_coincidence_exact(&twice, &once).is_some());
    }

    /// Doot Round 7b P0 #3: a positive-width sliver `[1, 1 + 2^-48]` whose outer edge sits `0.5`
    /// away from `B` MUST NOT be omitted by `restrict_to_domain` / Tier 2 proximity.
    #[test]
    fn p0_narrow_sliver_2_pow_neg_48_is_never_omitted() {
        let delta = det::powi(2.0, -48);
        let uk_a = vec![0.0, 0.0, 1.0, 1.0 + 2.0 * delta, 1.0 + 2.0 * delta];
        let vk = vec![0.0, 0.0, 1.0, 1.0];
        let pts_a = vec![
            vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            vec![[1.0 + 2.0 * delta, 0.0, 1.0], [1.0 + 2.0 * delta, 1.0, 1.0]],
        ];
        let nurb_a = make_nurb(1, 1, uk_a, vk.clone(), pts_a);
        // Outward restriction MUST retain the positive-width sliver piece `[1, 1 + delta]`,
        // and Tier 2 proximity MUST reject!
        let nurb_b_unit = make_nurb(
            1,
            1,
            vk.clone(),
            vk.clone(),
            vec![
                vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            ],
        );
        let src_a = SurfaceNet::from_nurb(&nurb_a)
            .unwrap()
            .restrict_to_domain_directed([0.0, 1.0 + delta, 0.0, 1.0], true)
            .unwrap();
        assert_eq!(
            src_a.pieces.len(),
            2,
            "narrow sliver [1, 1 + 2^-48] MUST be preserved as a piece"
        );
        let tgt_b = SurfaceNet::from_nurb(&nurb_b_unit).unwrap();
        assert!(
            certify_nets_within_tolerance(&src_a, &tgt_b, 1e-5, true).is_none(),
            "proximity A <-> B MUST reject when sliver [1, 1 + 2^-48] sits 0.5 away"
        );
        let uk_b = vec![-0.1, -0.1, 1.0, 1.0];
        let nurb_b = make_nurb(
            1,
            1,
            uk_b,
            vk,
            vec![
                vec![[-0.1, 0.0, 0.0], [-0.1, 1.0, 0.0]],
                vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            ],
        );
        let tgt_b_ext = SurfaceNet::from_nurb(&nurb_b).unwrap();
        assert!(
            certify_nets_within_tolerance(&src_a, &tgt_b_ext, 1e-5, false).is_none(),
            "sliver [1, 1 + 2^-48] at distance 0.5 MUST NOT be omitted!"
        );
    }

    /// Doot Round 7c numerical fix: `bezier_distance_upper_bound` and `certify_nurbs_within_tolerance`
    /// must NOT underflow squared differences to `0.0` at `s = 2^-600` (`tol = s / 2`).
    #[test]
    fn bezier_distance_upper_bound_no_underflow_at_two_to_minus_600() {
        let s = det::powi(2.0, -600);
        let tol = 0.5 * s;
        let k1 = vec![0.0, 0.0, 1.0, 1.0];
        // 1. Constant-weight `A(u, v) = (s*u, s*v, 0)` vs `B(u, v) = (s*u, s*v, s)`.
        let a_tiny = make_nurb(
            1,
            1,
            k1.clone(),
            k1.clone(),
            vec![
                vec![[0.0, 0.0, 0.0], [0.0, s, 0.0]],
                vec![[s, 0.0, 0.0], [s, s, 0.0]],
            ],
        );
        let b_tiny = make_nurb(
            1,
            1,
            k1.clone(),
            k1.clone(),
            vec![
                vec![[0.0, 0.0, s], [0.0, s, s]],
                vec![[s, 0.0, s], [s, s, s]],
            ],
        );
        let na = SurfaceNet::from_nurb(&a_tiny).unwrap();
        let nb = SurfaceNet::from_nurb(&b_tiny).unwrap();
        let bnd = bezier_distance_upper_bound(&na.pieces[0], &nb.pieces[0]).unwrap();
        assert!(
            bnd >= s,
            "constant-weight bound at s=2^-600 must be >= s ({s:e}), got {bnd:e}"
        );
        assert!(
            certify_nurbs_within_tolerance(&a_tiny, &b_tiny, tol, true).is_none(),
            "A=(su,sv,0) vs B=(su,sv,s) at tol=s/2 must NOT certify"
        );

        // 2. General rational unequal-degree path at `s = 2^-600`.
        let k2 = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let b_rat = make_rat_nurb(
            2,
            2,
            k2.clone(),
            k2,
            vec![
                vec![[0.0, 0.0, s], [0.0, 0.5 * s, s], [0.0, s, s]],
                vec![[0.5 * s, 0.0, s], [0.5 * s, 0.5 * s, s], [0.5 * s, s, s]],
                vec![[s, 0.0, s], [s, 0.5 * s, s], [s, s, s]],
            ],
            vec![
                vec![1.0, 1.5, 1.0],
                vec![1.5, 2.0, 1.5],
                vec![1.0, 1.5, 1.0],
            ],
        );
        let nb_rat = SurfaceNet::from_nurb(&b_rat).unwrap();
        let bnd_rat = bezier_distance_upper_bound(&na.pieces[0], &nb_rat.pieces[0]).unwrap();
        assert!(
            bnd_rat >= s,
            "rational bound at s=2^-600 must be >= s ({s:e}), got {bnd_rat:e}"
        );

        // 3. Unit-tangent sheets offset by `s = 2^-600` (so Newton converges and reaches
        //    `bezier_distance_upper_bound` inside `certify_nurbs_within_tolerance`).
        let a_unit = make_nurb(
            1,
            1,
            k1.clone(),
            k1.clone(),
            vec![
                vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            ],
        );
        let b_unit = make_nurb(
            1,
            1,
            k1.clone(),
            k1,
            vec![
                vec![[0.0, 0.0, s], [0.0, 1.0, s]],
                vec![[1.0, 0.0, s], [1.0, 1.0, s]],
            ],
        );
        assert!(
            certify_nurbs_within_tolerance(&a_unit, &b_unit, tol, true).is_none(),
            "unit sheets offset by 2^-600 at tol=s/2 must NOT certify"
        );
        let ok_bnd = certify_nurbs_within_tolerance(&a_unit, &b_unit, 2.0 * s, true).unwrap();
        assert!(
            ok_bnd >= s && ok_bnd <= 2.0 * s,
            "unit sheets offset by 2^-600 at tol=2s must certify in [s, 2s], got {ok_bnd:e}"
        );
    }

    /// Doot Round 7d #3: identical degree-`(1, 1)` patches with full-multiplicity interior
    /// jump knot `[0, 0, 1/2, 1/2, 1, 1]` and discontinuous x-values `[0, 1, 10, 11]` MUST
    /// be refused (`None`), never canceling the interface between `x = 1` and `x = 10`.
    #[test]
    fn discontinuous_full_multiplicity_knot_refused() {
        let poles = vec![
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 1.0, 0.0],
            [11.0, 0.0, 0.0],
            [11.0, 1.0, 0.0],
        ];
        let pieces = vec![
            BezCell {
                u0: 0.0,
                u1: 0.5,
                v0: 0.0,
                v1: 1.0,
                du: 1,
                dv: 1,
                c: vec![
                    [0.0, 0.0, 0.0, 1.0],
                    [0.0, 1.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0, 1.0],
                    [1.0, 1.0, 0.0, 1.0],
                ],
                err_xyz: 0.0,
                err_w: 0.0,
            },
            BezCell {
                u0: 0.5,
                u1: 1.0,
                v0: 0.0,
                v1: 1.0,
                du: 1,
                dv: 1,
                c: vec![
                    [10.0, 0.0, 0.0, 1.0],
                    [10.0, 1.0, 0.0, 1.0],
                    [11.0, 0.0, 0.0, 1.0],
                    [11.0, 1.0, 0.0, 1.0],
                ],
                err_xyz: 0.0,
                err_w: 0.0,
            },
        ];
        let u_knots = vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0];
        let v_knots = vec![0.0, 0.0, 1.0, 1.0];
        let net_a = SurfaceNet::from_cartesian_patch_and_pieces(
            1,
            1,
            4,
            2,
            u_knots.clone(),
            v_knots.clone(),
            poles.clone(),
            None,
            [0.0, 1.0, 0.0, 1.0],
            pieces.clone(),
        )
        .unwrap();
        let net_b = SurfaceNet::from_cartesian_patch_and_pieces(
            1,
            1,
            4,
            2,
            u_knots,
            v_knots,
            poles,
            None,
            [0.0, 1.0, 0.0, 1.0],
            pieces,
        )
        .unwrap();
        assert!(
            certify_bspline_coincidence_exact(&net_a, &net_b).is_none(),
            "discontinuous full-multiplicity knot `[0, 0, 1/2, 1/2, 1, 1]` must be refused"
        );
    }

    /// Doot Round 7d false-negative check: planar `A` vs piecewise-linear `B` sharing XY
    /// with `z = [0, 0, 1]` at breaks `[0, 2^-48, 1]` MUST NOT be erased by the floating
    /// prefilter `fp_map_definitely_not_identical`; `ExactRat` must certify the exact
    /// `[0, 2^-48]` strip!
    #[test]
    fn narrow_2_pow_neg_48_knot_not_erased_by_fp_prefilter() {
        let w = det::powi(2.0, -48);
        let a = make_nurb(
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
            vec![
                vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            ],
        );
        let b = make_nurb(
            1,
            1,
            vec![0.0, 0.0, w, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
            vec![
                vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                vec![[w, 0.0, 0.0], [w, 1.0, 0.0]],
                vec![[1.0, 0.0, 1.0], [1.0, 1.0, 1.0]],
            ],
        );
        let na = SurfaceNet::from_nurb(&a).unwrap();
        let nb = SurfaceNet::from_nurb(&b).unwrap();
        let cert = certify_bspline_coincidence_exact(&na, &nb)
            .expect("exact `[0, 2^-48]` coincident strip must NOT be erased by floating prefilter");
        assert_eq!(cert.u_grid.len(), 3);
        assert_eq!(cert.u_grid[1], w);
        assert_eq!(cert.cells[0][0], CellVerdict::Identical);
        assert_eq!(cert.cells[1][0], CellVerdict::GraphPeelApart);
        assert!(cert.fully_resolved());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
