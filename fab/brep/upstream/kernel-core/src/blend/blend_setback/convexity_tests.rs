
    use super::*;
    use crate::blend::blend_setback::{Net, Tensor};

    #[test]
    fn sector_piece_substitution_preserves_components_and_free_directions() {
        // Constant polynomials with different degrees make elevation/splitting
        // independently checkable; reordered indices exercise the affine mapping.
        let constant = |p, q, value| Tensor {
            p,
            q,
            c: vec![value; (p + 1) * (q + 1)],
        };
        let q0 = [
            constant(1, 0, 1.0),
            constant(0, 2, -2.0),
            constant(0, 0, 4.0),
        ];
        let qj = [
            vec![constant(0, 0, 2.0), constant(1, 0, 5.0)],
            vec![constant(0, 1, -3.0), constant(0, 0, 4.0)],
            vec![constant(0, 0, 7.0), constant(0, 2, -6.0)],
        ];
        let pieces = sector_pieces(
            &[2, 0],
            &q0,
            &qj,
            0.0,
            &[0.25, 99.0, -0.5],
            &[vec![2.0, 0.0, -1.0], vec![-3.0, 0.0, 0.0]],
            2,
        )
        .unwrap();
        assert_eq!(pieces.scale, 7.0);
        assert_eq!(pieces.theta.len(), GRAPH_DIRECTIONS + 2);
        assert_eq!(&pieces.theta[..2], &[0.0, 0.0]);
        assert_eq!(pieces.theta.last(), Some(&PI));
        let expected = [1.25, 0.5, -1.0, 8.0, -15.0, 11.0, -12.0, -19.0, 18.0];
        for (component, value) in pieces.pc0.iter().chain(&pieces.pcf).zip(expected) {
            assert_eq!(component.len(), 4);
            for piece in component {
                assert_eq!((piece.p, piece.q), (1, 2));
                assert!(piece.c.iter().all(|&c| c == value));
            }
        }
    }

    /// A planar degree (2, 2) net over the unit square, moved along z by one unknown times
    /// the bump `u^2 + v^2` (Bernstein coefficients `b_i + b_j`, `b = (0, 0, 1)`).
    fn bump_patch() -> AffinePatch {
        let mut pts = Vec::new();
        for i in 0..3 {
            for j in 0..3 {
                pts.push([f64::from(i) / 2.0, f64::from(j) / 2.0, 0.0, 1.0]);
            }
        }
        let b = [0.0, 0.0, 1.0];
        let mut z = Vec::new();
        for bi in b {
            for bj in b {
                z.push(bi + bj);
            }
        }
        AffinePatch {
            base: Net { p: 2, q: 2, pts },
            index: vec![0],
            z: vec![Tensor { p: 2, q: 2, c: z }],
        }
    }

    fn satisfied(sc: &SectorConditions, t: f64) -> bool {
        sc.c.iter().zip(&sc.b).all(|(&c, &b)| c * t >= b)
    }

    #[test]
    fn a_bump_is_convex_on_one_side_only() {
        let patches = [bump_patch()];
        let e = Vec3::new(0.0, 0.0, 1.0);
        let curvatures = patch_curvatures(&patches, e, 6).unwrap().unwrap();
        assert_eq!(curvatures.len(), 1);
        assert_eq!(curvatures[0].side.abs(), 1.0);
        let sc =
            sector_conditions(&patches, &curvatures, &[-1.0], &[0.0], &[vec![1.0]], 1).unwrap();
        assert!(!sc.b.is_empty());
        assert_eq!(sc.c.len(), sc.b.len());
        // z = t (u^2 + v^2) bends one way for t > 0 and the other for t < 0: exactly one of
        // them meets every sector condition
        assert_ne!(satisfied(&sc, 1.0), satisfied(&sc, -1.0));
        // and the flat patch (t = 0) sits on the boundary, held a little inside: not met
        assert!(!satisfied(&sc, 0.0));
    }

    #[test]
    fn streamed_planar_rows_match_dense_bits() {
        let patches = [bump_patch(), bump_patch()];
        let curvatures = patch_curvatures(&patches, Vec3::new(0.0, 0.0, 1.0), 6)
            .unwrap()
            .unwrap();
        // Duplicate and non-fan kernel angles retain their exact sorted positions.
        for kernel in [[-1.0, -1.0], [0.0, PI / 16.0], [0.123, 2.345]] {
            for yp in [-0.7, 0.0, 1.125] {
                let basis = [vec![0.3], vec![-2.125]];
                let dense =
                    sector_conditions(&patches, &curvatures, &kernel, &[yp], &basis, 2).unwrap();
                let streamed =
                    sector_rows(&patches, &curvatures, &kernel, &[yp], &basis, 2).unwrap();
                assert_eq!(streamed.rows_built(), 0);
                let mut scratch = vec![99.0; 9];
                let mut row = 0;
                for slot in 0..streamed.slot_count() {
                    let Some(b) = streamed.row(slot, &mut scratch).unwrap() else {
                        continue;
                    };
                    assert_eq!(scratch.len(), 2);
                    assert_eq!(b.to_bits(), dense.b[row].to_bits(), "slot {slot}");
                    for (f, &c) in scratch.iter().enumerate() {
                        assert_eq!(c.to_bits(), dense.c[row * 2 + f].to_bits(), "slot {slot}");
                    }
                    row += 1;
                }
                assert_eq!(row, dense.b.len());
                assert_eq!(streamed.rows_built(), streamed.slot_count());
            }
        }
    }

    fn slot_patch() -> (Vec<Vec<Tensor>>, Vec<Vec<Tensor>>) {
        let mut pc0 = vec![Vec::new(); 3];
        let mut pcf = vec![Vec::new(); 3];
        for k in 0..3 {
            for piece in 0..2 {
                let mut constant = t_make(0, 1);
                let mut free = t_make(0, 1);
                for i in 0..2 {
                    constant.c[i] = if k == 1 {
                        0.0
                    } else {
                        -((1 + 2 * piece + i) as f64)
                    };
                    free.c[i] = if k == 1 { 0.0 } else { 1.0 };
                }
                pc0[k].push(constant);
                pcf[k].push(free);
            }
        }
        (pc0, pcf)
    }

    #[test]
    fn skipped_slots_keep_patch_piece_coefficient_and_pair_order() {
        let mut rows = SectorRows::new(1);
        for _ in 0..2 {
            let (pc0, pcf) = slot_patch();
            rows.add_patch(&[0.0, PI / 2.0, PI], 1.0, 1.0, 1e-12, pc0, &pcf)
                .unwrap();
        }
        assert_eq!(rows.slot_count(), 32);
        let mut scratch = Vec::new();
        for slot in 0..rows.slot_count() {
            let b = rows.row(slot, &mut scratch).unwrap();
            assert_eq!(b.is_some(), slot % 2 == 0, "slot {slot}");
            if let Some(b) = b {
                assert_eq!(scratch, [1.0]);
                assert_eq!(b, (1 + (slot % 16) / 4) as f64 + 1e-12);
            }
        }
        assert!(rows.row(rows.slot_count(), &mut scratch).is_err());
    }

    #[test]
    fn row_threshold_and_curved_margin_keep_their_arithmetic() {
        let scale = 1.7;
        let factor = 13.25;
        let inside = 1e-12 * factor * scale;
        let threshold: f64 = 1e-11 * scale;
        for magnitude in [threshold, f64::from_bits(threshold.to_bits() + 1), 0.125] {
            let mut pc0 = Vec::new();
            let mut pcf = Vec::new();
            for k in 0..3 {
                pc0.push(vec![Tensor {
                    p: 0,
                    q: 0,
                    c: vec![if k == 0 { -0.37 } else { 0.0 }],
                }]);
                pcf.push(vec![Tensor {
                    p: 0,
                    q: 0,
                    c: vec![if k == 0 { magnitude } else { 0.0 }],
                }]);
            }
            let mut rows = SectorRows::new(1);
            rows.add_patch(&[0.0, PI], -1.0, scale, inside, pc0, &pcf)
                .unwrap();
            let mut scratch = Vec::new();
            let b = rows.row(0, &mut scratch).unwrap();
            if magnitude == threshold {
                assert_eq!(b, None);
            } else {
                assert_eq!(scratch, [-1.0]);
                assert_eq!(
                    b.unwrap().to_bits(),
                    ((-0.37 + inside) / magnitude).to_bits()
                );
            }
        }
    }

    #[test]
    fn incompatible_piece_arrays_are_rejected() {
        let mut rows = SectorRows::new(1);
        let (pc0, mut pcf) = slot_patch();
        pcf[1].pop();
        assert!(rows
            .add_patch(&[0.0, PI], 1.0, 1.0, 1e-12, pc0, &pcf)
            .is_err());
        assert_eq!(rows.slot_count(), 0);
    }

    struct ExactRows<'a>(&'a SectorRows);

    impl QpRows for ExactRows<'_> {
        fn slot_count(&self) -> usize {
            self.0.slot_count()
        }
        fn row(&self, slot: usize, scratch: &mut Vec<f64>) -> Result<Option<f64>> {
            self.0.row(slot, scratch)
        }
    }

    #[test]
    fn cheap_scan_preserves_exact_violations_and_native_rounding() {
        for scale in [1.0, 1e-300, 1e280, f64::INFINITY, f64::NAN] {
            for side in [-1.0, 1.0] {
                let (mut pc0, mut pcf) = slot_patch();
                for t in pc0.iter_mut().chain(&mut pcf).flatten() {
                    for c in &mut t.c {
                        *c *= scale;
                    }
                }
                let mut rows = SectorRows::new(1);
                rows.add_patch(
                    &[0.0, 0.0, 0.123, PI / 2.0, PI],
                    side,
                    scale,
                    1e-12 * 13.25 * scale,
                    pc0,
                    &pcf,
                )
                .unwrap();
                for y in [
                    -1e300,
                    -5.0,
                    0.0,
                    1.0,
                    4.0,
                    5.0,
                    1e300,
                    f64::INFINITY,
                    f64::NAN,
                ] {
                    for native in [false, true] {
                        let taken: Vec<_> = (0..rows.slot_count()).map(|i| i % 7 == 0).collect();
                        let expected = ExactRows(&rows)
                            .violated(&[y], 1e-12, &taken, native)
                            .unwrap();
                        let actual = rows.violated(&[y], 1e-12, &taken, native).unwrap();
                        let bits = |v: Vec<(f64, usize)>| {
                            v.into_iter()
                                .map(|(slack, slot)| (slack.to_bits(), slot))
                                .collect::<Vec<_>>()
                        };
                        assert_eq!(
                            bits(actual),
                            bits(expected),
                            "scale={scale} side={side} y={y} native={native}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn cheap_scan_skips_satisfied_rows_but_keeps_margin_boundary() {
        let (pc0, pcf) = slot_patch();
        let mut rows = SectorRows::new(1);
        rows.add_patch(&[0.0, 0.0, PI / 2.0, PI], 1.0, 1.0, 1e-12, pc0, &pcf)
            .unwrap();
        let taken = vec![false; rows.slot_count()];
        assert!(rows
            .violated(&[5.0], 0.0, &taken, false)
            .unwrap()
            .is_empty());
        assert!(rows.rows_built() < rows.slot_count());
        for y in [1.0, 1.0 + 1e-12, 4.0, 4.0 + 1e-12] {
            assert_eq!(
                rows.violated(&[y], 0.0, &taken, false).unwrap(),
                ExactRows(&rows).violated(&[y], 0.0, &taken, false).unwrap()
            );
        }
    }

    #[test]
    fn constructor_rejects_overflow_and_handles_empty_shapes() {
        let (pc0, pcf) = slot_patch();
        assert!(SectorRows::new(usize::MAX)
            .add_patch(&[0.0, PI], 1.0, 1.0, 0.0, pc0, &pcf)
            .is_err());
        let mut rows = SectorRows::new(0);
        rows.add_patch(&[0.0, PI], 1.0, 0.0, 0.0, vec![vec![]; 3], &[])
            .unwrap();
        assert_eq!(rows.slot_count(), 0);
        assert!(rows.row(0, &mut Vec::new()).is_err());
        assert!(rows.violated(&[], 0.0, &[], false).unwrap().is_empty());
        assert!(rows
            .add_patch(&[], 1.0, 0.0, 0.0, vec![vec![]; 3], &[])
            .is_err());
    }

    #[test]
    fn normalization_underflow_requires_exact_fallback() {
        let scalar = |c| {
            vec![Tensor {
                p: 0,
                q: 0,
                c: vec![c],
            }]
        };
        let mut rows = SectorRows::new(2);
        rows.add_patch(
            &[0.0, 0.0],
            1.0,
            1.0,
            0.0,
            vec![scalar(-0.5), scalar(0.0), scalar(0.0)],
            &[
                scalar(1e-100),
                scalar(1e300),
                scalar(0.0),
                scalar(0.0),
                scalar(0.0),
                scalar(0.0),
            ],
        )
        .unwrap();
        // The unnormalized value is positive, but the first normalized row
        // coefficient rounds to zero. The exact programme therefore violates it.
        let y = [1e100, 0.0];
        let taken = vec![false; rows.slot_count()];
        let expected = ExactRows(&rows).violated(&y, 0.0, &taken, false).unwrap();
        assert_eq!(expected.len(), 2);
        assert_eq!(rows.violated(&y, 0.0, &taken, false).unwrap(), expected);
    }

    #[test]
    fn full_direction_fan_avoids_materializing_satisfied_rows() {
        let (pc0, pcf) = slot_patch();
        let theta: Vec<_> = (0..=GRAPH_DIRECTIONS)
            .map(|i| PI * i as f64 / GRAPH_DIRECTIONS as f64)
            .collect();
        let mut rows = SectorRows::new(1);
        rows.add_patch(&theta, 1.0, 1.0, 1e-12, pc0, &pcf).unwrap();
        let taken = vec![false; rows.slot_count()];
        assert_eq!(rows.slot_count(), 128);
        assert!(rows.violated(&[5.0], 0.0, &taken, true).unwrap().is_empty());
        assert_eq!(rows.rows_built(), 0);
        assert!(ExactRows(&rows)
            .violated(&[5.0], 0.0, &taken, true)
            .unwrap()
            .is_empty());
        assert_eq!(rows.rows_built(), rows.slot_count());
    }

    #[test]
    fn long_signed_affine_scan_matches_exact_near_inward_boundary() {
        const FREE: usize = 154;
        let scalar = |c| {
            vec![Tensor {
                p: 0,
                q: 0,
                c: vec![c],
            }]
        };
        let y: Vec<_> = (0..FREE)
            .map(|f| if f % 3 == 0 { -0.75 } else { 1.125 })
            .collect();
        let mut skipped = 0;
        let mut built = 0;
        for side in [-1.0, 1.0] {
            for delta in [-1.0, -1e-8, -1e-12, 0.0, 1e-12, 1e-8, 1.0] {
                let mut pc0 = Vec::new();
                let mut pcf = Vec::new();
                for k in 0..3 {
                    let mut sum = 0.0;
                    for (f, &yf) in y.iter().enumerate() {
                        let sign = if (f + k) % 2 == 0 { 1.0 } else { -1.0 };
                        let c = sign * ((f % 7 + 1) as f64 / 13.0) * (k + 1) as f64;
                        sum += yf * c;
                        pcf.push(scalar(c));
                    }
                    pc0.push(scalar(-sum + delta));
                }
                let mut rows = SectorRows::new(FREE);
                rows.add_patch(
                    &[0.0, 0.0, 0.123, PI / 2.0, PI],
                    side,
                    1.0,
                    1e-12 * 13.25,
                    pc0,
                    &pcf,
                )
                .unwrap();
                let taken = vec![false; rows.slot_count()];
                for native in [false, true] {
                    let before = rows.rows_built();
                    let actual = rows.violated(&y, 0.0, &taken, native).unwrap();
                    let exact_builds = rows.rows_built() - before;
                    built += exact_builds;
                    skipped += rows.slot_count() - exact_builds;
                    let expected = ExactRows(&rows).violated(&y, 0.0, &taken, native).unwrap();
                    assert_eq!(
                        actual, expected,
                        "side={side} delta={delta} native={native}"
                    );
                }
            }
        }
        assert!(built > 0, "near-boundary rows require exact arithmetic");
        assert!(skipped > 0, "well-inside rows still use the cheap bound");
    }

    /// The rows a scan proves still skipped from an earlier scan's values (`Seen`) are the
    /// rows a first scan at the same `y` skips: the same violated rows, slacks and exact rows
    /// built as a new programme's scan, over `y` moving by steps from 1e-14 to 10.
    #[test]
    fn later_scans_are_a_first_scans_bits() {
        const FREE: usize = 40;
        let scalar = |c| {
            vec![Tensor {
                p: 0,
                q: 2,
                c: vec![c, 0.5 * c, -0.25 * c],
            }]
        };
        let base: Vec<f64> = (0..FREE)
            .map(|f| if f % 3 == 0 { -0.75 } else { 1.125 })
            .collect();
        let patch = |delta: f64| {
            let mut pc0 = Vec::new();
            let mut pcf = Vec::new();
            for k in 0..3 {
                let mut sum = 0.0;
                for (f, &yf) in base.iter().enumerate() {
                    let sign = if (f + k) % 2 == 0 { 1.0 } else { -1.0 };
                    let c = sign * ((f % 7 + 1) as f64 / 13.0) * (k + 1) as f64;
                    sum += yf * c;
                    pcf.push(scalar(c));
                }
                pc0.push(scalar(-sum + delta + k as f64));
            }
            (pc0, pcf)
        };
        let theta: Vec<f64> = (0..=GRAPH_DIRECTIONS)
            .map(|k| PI * k as f64 / GRAPH_DIRECTIONS as f64)
            .collect();
        let mut skipped_later = 0;
        for side in [-1.0, 1.0] {
            for delta in [-1.0, -1e-9, 0.0, 1e-9, 1.0, 50.0] {
                let make = || {
                    let (pc0, pcf) = patch(delta);
                    let mut rows = SectorRows::new(FREE);
                    rows.add_patch(&theta, side, 1.0, 1e-12, pc0, &pcf).unwrap();
                    rows
                };
                let kept = make();
                for native in [false, true] {
                    for (step, size) in [0.0, 1e-14, 1e-10, 1e-6, 1e-3, 0.1, 10.0]
                        .into_iter()
                        .enumerate()
                    {
                        let y: Vec<f64> = base
                            .iter()
                            .enumerate()
                            .map(|(f, &v)| v + size * if (f + step) % 2 == 0 { 1.0 } else { -0.5 })
                            .collect();
                        let taken: Vec<bool> = (0..kept.slot_count())
                            .map(|i| (i + step) % 11 == 0)
                            .collect();
                        let fresh = make();
                        let before = kept.rows_built();
                        let later = kept.violated(&y, 1e-13, &taken, native).unwrap();
                        let first = fresh.violated(&y, 1e-13, &taken, native).unwrap();
                        let bits = |v: &[(f64, usize)]| {
                            v.iter()
                                .map(|&(slack, slot)| (slack.to_bits(), slot))
                                .collect::<Vec<_>>()
                        };
                        assert_eq!(
                            bits(&later),
                            bits(&first),
                            "side={side} delta={delta} native={native} size={size}"
                        );
                        assert_eq!(kept.rows_built() - before, fresh.rows_built());
                        skipped_later += kept.slot_count() - fresh.rows_built();
                    }
                }
            }
        }
        assert!(skipped_later > 0);
    }

    #[test]
    fn native_row_order_fixture_matches_integrated_streamed_solver() {
        use super::super::qp::{dual_qp_source, QpOutcome, QpStats};

        // Same inputs as harness/cpp/tests/blend_setback_streamed_row_order.cpp:
        // two patches, one coefficient, four direction pairs, alternating skips.
        let mut rows = SectorRows::new(1);
        for _ in 0..2 {
            let mut pc0 = Vec::new();
            let mut pcf = Vec::new();
            for k in 0..3 {
                let mut constant = t_make(0, 0);
                let mut free = t_make(0, 0);
                constant.c[0] = if k == 1 { 0.0 } else { -1.0 };
                free.c[0] = if k == 1 { 0.0 } else { 1.0 };
                pc0.push(vec![constant]);
                pcf.push(vec![free]);
            }
            rows.add_patch(&[0.0, PI / 2.0, PI], 1.0, 1.0, 1e-12, pc0, &pcf)
                .unwrap();
        }
        assert_eq!(rows.slot_count(), 8);
        let mut stats = QpStats::default();
        let result = dual_qp_source(&[1.0], &[0.0], &rows, 1, 1e-13, false, &mut stats).unwrap();
        assert_eq!(result, QpOutcome::Solved(vec![1.0 + 1e-12]));
        assert_eq!(stats.peak_rows_held, 4);
        assert_eq!(stats.steps, 3);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
