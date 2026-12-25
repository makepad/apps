
    use super::*;

    fn raw_probe_graph(du: usize, knots: &[f64], rows: &[(f64, f64)], w: f64) -> RawBSplineNet {
        RawBSplineNet {
            u_degree: du,
            v_degree: 1,
            u_count: rows.len(),
            v_count: 2,
            u_knots: knots.to_vec(),
            v_knots: vec![0.0, 0.0, 1.0, 1.0],
            poles: RawPoles::Homogeneous(
                rows.iter()
                    .flat_map(|&(x, z)| {
                        [0.0, 1.0]
                            .into_iter()
                            .map(move |y| [x * w, y * w, z * w, w])
                    })
                    .collect(),
            ),
            clip_domain: None,
        }
    }

    fn raw_probe_domain(r: &RawBSplineNet) -> [ExactRat; 4] {
        [
            r.u_knots[r.u_degree],
            r.u_knots[r.u_count],
            r.v_knots[r.v_degree],
            r.v_knots[r.v_count],
        ]
        .map(|x| ExactRat::from_f64(x).unwrap())
    }

    fn raw_probe(a: &RawBSplineNet, b: &RawBSplineNet, map: &ExactAffineMap) -> Option<bool> {
        raw_map_has_point_mismatch(
            a,
            b,
            map,
            &raw_probe_domain(a),
            &raw_probe_domain(b),
            MAX_RAW_WITNESS_KNOTS,
        )
    }

    #[test]
    fn raw_p8_point_disagrees_at_one_ulp_and_can_mark_a_partial_map() {
        let k = [0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
        let xs = [0.0, 0.25, 0.5, 0.75, 1.0];
        let a = raw_probe_graph(2, &k, &xs.map(|x| (x, 1.0)), 1.0);
        let b = raw_probe_graph(2, &k, &xs.map(|x| (x, 1.0 + f64::EPSILON)), 2.0);
        let id = ExactAffineMap::identity(false);
        assert_eq!(raw_probe(&a, &b, &id), Some(true));
        assert_eq!(raw_probe(&a, &a, &id), Some(false));
        let a = raw_probe_graph(1, &[0.0, 0.0, 1.0, 1.0], &[(0.0, 1.0), (1.0, 1.0)], 1.0);
        let b = raw_probe_graph(
            1,
            &[0.0, 0.0, 0.5, 1.0, 1.0],
            &[(0.0, 1.0), (0.5, 1.0), (1.0, 2.0)],
            1.0,
        );
        // This says the map cannot qualify as full. It does not deny the
        // genuine identical left half, which a deferred exact replay keeps.
        assert_eq!(raw_probe(&a, &b, &id), Some(true));
    }

    #[test]
    fn raw_p8_witness_uses_one_off_knot_probe_when_regular_probes_are_unavailable() {
        let k = [0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0];
        let xs = [0.0, 0.25, 0.5, 0.75, 1.0];
        let a = raw_probe_graph(1, &k, &xs.map(|x| (x, 1.0)), 1.0);
        let b = raw_probe_graph(
            1,
            &k,
            &xs.map(|x| (x, if x == 0.0 { 2.0 } else { 1.0 })),
            2.0,
        );
        let map = ExactAffineMap::identity(false);
        let knots = f64_slice_to_exact(&k).unwrap();
        for u in [0.25, 0.5, 0.75] {
            assert!(raw_basis_at(&knots, 1, xs.len(), &ExactRat::from_f64(u).unwrap()).is_none());
        }
        // Only the first span differs: at u=1/8 the heights are 1 and 3/2.
        // Equality at the fallback is still not a positive identity proof.
        assert_eq!(raw_probe(&a, &b, &map), Some(true));
        assert_eq!(raw_probe(&a, &a, &map), Some(false));
    }

    #[test]
    fn exact_clamped_corner_limits_only_disprove_corresponding_maps() {
        let k = [0.0, 0.0, 1.0, 1.0];
        let domain = [0.0, 1.0, 0.0, 1.0];
        let a = raw_probe_graph(1, &k, &[(0.0, 1.0), (1.0, 2.0)], 1.0);
        let ac = clamped_corner_intervals(&a, domain).unwrap();
        for swap in [false, true] {
            for flip_u in [false, true] {
                for flip_v in [false, true] {
                    let mut b = a.clone();
                    let RawPoles::Homogeneous(source) = &a.poles else {
                        unreachable!();
                    };
                    let RawPoles::Homogeneous(target) = &mut b.poles else {
                        unreachable!();
                    };
                    // Move the input corners to their independently computed target
                    // locations, with an extreme but exactly proportional weight gauge.
                    let gauge = crate::math::det::powi(2.0, -600);
                    for u in 0..2 {
                        for v in 0..2 {
                            let x = if flip_u { 1 - u } else { u };
                            let y = if flip_v { 1 - v } else { v };
                            let row = if swap { y } else { x };
                            let col = if swap { x } else { y };
                            target[row * 2 + col] = source[u * 2 + v].map(|p| p * gauge);
                        }
                    }
                    let shifted = [2.0, 5.0, -3.0, 0.0];
                    b.u_knots = k.map(|x| 2.0 + 3.0 * x).to_vec();
                    b.v_knots = k.map(|x| -3.0 + 3.0 * x).to_vec();
                    let bc = clamped_corner_intervals(&b, shifted).unwrap();
                    assert!(!dihedral_corner_mismatch(&ac, &bc, swap, flip_u, flip_v));
                    assert!(dihedral_corner_mismatch(&ac, &bc, swap, !flip_u, flip_v));
                    b.clip_domain = Some([2.5, 5.0, -3.0, 0.0]);
                    assert!(clamped_corner_intervals(&b, shifted).is_none());
                }
            }
        }
        assert!(clamped_corner_intervals(&a, [0.125, 1.0, 0.0, 1.0]).is_none());
        let zero_end_span = raw_probe_graph(
            1,
            &[0.0, 0.0, 0.0, 1.0, 1.0],
            &[(0.0, 0.0), (0.0, 1.0), (1.0, 2.0)],
            1.0,
        );
        assert!(clamped_corner_intervals(&zero_end_span, domain).is_none());
    }

    #[test]
    fn raw_p8_dihedral_interval_refuses_a_gap_without_changing_exact_matches() {
        let k = [0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0];
        let xs = [0.0, 0.25, 0.5, 0.75, 1.0];
        let a = raw_probe_graph(1, &k, &xs.map(|x| (x, 1.0)), 1.0);
        let b = raw_probe_graph(
            1,
            &k,
            &xs.map(|x| (x, if x == 0.0 { 2.0 } else { 1.0 })),
            2.0,
        );
        assert!(raw_dihedral_fp_mismatch(
            &a,
            &b,
            false,
            false,
            false,
            MAX_RAW_WITNESS_KNOTS
        ));
        let same = raw_probe_graph(1, &k, &xs.map(|x| (x, 1.0)), 1.0e-200);
        assert!(!raw_dihedral_fp_mismatch(
            &a,
            &same,
            false,
            false,
            false,
            MAX_RAW_WITNESS_KNOTS
        ));
        let mut reverse = raw_probe_graph(1, &k, &xs.map(|x| (1.0 - x, 1.0)), 4.0);
        reverse.u_knots = k.map(|u| u * 3.0 + 2.0).to_vec();
        assert!(!raw_dihedral_fp_mismatch(
            &a,
            &reverse,
            false,
            true,
            false,
            MAX_RAW_WITNESS_KNOTS
        ));
        assert!(raw_dihedral_fp_mismatch(
            &a,
            &reverse,
            false,
            false,
            false,
            MAX_RAW_WITNESS_KNOTS
        ));
    }

    #[test]
    fn raw_p8_witness_nonuniform_rational_point_has_independent_exact_value() {
        let mut a = raw_probe_graph(1, &[0.0, 0.0, 1.0, 1.0], &[(0.0, 1.0), (1.0, 2.0)], 1.0);
        // Euclidean u=0 row has w=1; u=1 row has w=2.
        a.poles = RawPoles::Homogeneous(vec![
            [0.0, 0.0, 1.0, 1.0],
            [0.0, 1.0, 1.0, 1.0],
            [2.0, 0.0, 4.0, 2.0],
            [2.0, 2.0, 4.0, 2.0],
        ]);
        let mut b = a.clone();
        b.u_knots = vec![2.0, 2.0, 5.0, 5.0];
        b.v_knots = vec![3.0, 3.0, 7.0, 7.0];
        let map = ExactAffineMap::dihedral_domain(
            &raw_probe_domain(&a),
            &raw_probe_domain(&b),
            false,
            false,
            false,
        )
        .unwrap();
        assert_eq!(raw_probe(&a, &b, &map), Some(false));
        let half = ExactRat::from_f64(0.5).unwrap();
        let (s, t) = map.apply_pair(&half, &half).unwrap();
        assert_eq!(
            (s.clone(), t.clone()),
            (
                ExactRat::from_f64(3.5).unwrap(),
                ExactRat::from_f64(5.0).unwrap()
            )
        );
        // At the tensor midpoint H is simply the average of the four listed
        // homogeneous poles: Cartesian x=2/3, y=1/2, z=5/3.
        let expected = [1.0, 0.75, 2.5, 1.5].map(|x| ExactRat::from_f64(x).unwrap());
        for (net, u, v) in [(&a, &half, &half), (&b, &s, &t)] {
            let ku = f64_slice_to_exact(&net.u_knots).unwrap();
            let kv = f64_slice_to_exact(&net.v_knots).unwrap();
            assert_eq!(
                eval_raw_homogeneous(net, &ku, &kv, u, v),
                Some(expected.clone())
            );
        }
    }

    /// Doot Round 7h #2: degree-1 exact homogeneous edge `[(0, 0, 0, 1), (w * R, 0, 0, w)]`
    /// with `w = 1/2 + 2^-100` and `R = 2^-1040`. In `f64`, `w` rounds to `1/2` and `w * R`
    /// rounds to `R / 2` so projected control-point errors are zero, yet the exact and rounded
    /// rational curves differ at `s = 1/2`. Multiplying the exact weight-error factor by the
    /// exact L1 radius INSIDE `ExactRat` before upward conversion guarantees `conv_err > 0.0`
    /// (never underflowing `(2^-100) * (2^-1040)` to `0.0`).
    #[test]
    fn weight_error_product_underflow_never_reports_zero_conv_err() {
        let half = ExactRat::from_f64(0.5).unwrap();
        let eps_w = ExactRat::from_f64(crate::math::det::powi(2.0, -100)).unwrap();
        let w = half.add(&eps_w).unwrap();
        let r = ExactRat::from_f64(f64::from_bits(1u64 << 34)).unwrap(); // 2^-1040 (subnormal)
        let wr = w.mul(&r).unwrap();
        let edge = [
            [
                ExactRat::zero(),
                ExactRat::zero(),
                ExactRat::zero(),
                ExactRat::one(),
            ],
            [wr, ExactRat::zero(), ExactRat::zero(), w],
        ];
        let span = exact_edge_to_span_curve(&edge).expect("span curve conversion must succeed");
        assert!(
            span.conv_err > 0.0 && span.conv_err.is_finite(),
            "positive weight-error product 2^-100 * 2^-1040 must NOT underflow conv_err to 0.0 (got {})",
            span.conv_err
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
