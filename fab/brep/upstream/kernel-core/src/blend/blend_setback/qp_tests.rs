
    use super::*;
    use std::cell::RefCell;

    /// Every other slot is absent, so source indices differ from dense indices.
    struct SparseRows {
        dense: Vec<(Vec<f64>, f64)>,
    }

    impl QpRows for SparseRows {
        fn slot_count(&self) -> usize {
            2 * self.dense.len()
        }

        fn row(&self, slot: usize, scratch: &mut Vec<f64>) -> Result<Option<f64>> {
            if slot & 1 == 1 {
                return Ok(None);
            }
            let (c, b) = &self.dense[slot / 2];
            scratch.clear();
            scratch.extend_from_slice(c);
            Ok(Some(*b))
        }
    }

    fn compare(gm: &[f64], g: &[f64], rows: &SparseRows, native: bool) -> QpOutcome {
        let c: Vec<f64> = rows.dense.iter().flat_map(|(c, _)| c.clone()).collect();
        let b: Vec<f64> = rows.dense.iter().map(|(_, b)| *b).collect();
        let expected = dual_qp(gm, g, &c, &b, g.len(), b.len(), 1.0e-13, native).unwrap();
        let streamed = dual_qp_source(
            gm,
            g,
            rows,
            g.len(),
            1.0e-13,
            native,
            &mut QpStats::default(),
        )
        .unwrap();
        assert_eq!(streamed, expected);
        assert_eq!(
            streamed,
            dual_qp_rows(gm, g, &c, &b, g.len(), b.len(), 1.0e-13, native).unwrap()
        );
        streamed
    }

    #[test]
    fn generated_rows_preserve_skips_ties_and_selection() {
        let rows = SparseRows {
            dense: vec![(vec![1.0], 1.0); 4],
        };
        let mut taken = vec![false; rows.slot_count()];
        assert_eq!(
            rows.violated(&[0.0], 1.0e-13, &taken, false).unwrap(),
            vec![(-1.0, 0), (-1.0, 2), (-1.0, 4), (-1.0, 6)]
        );
        taken[0] = true;
        assert_eq!(
            rows.violated(&[0.0], 1.0e-13, &taken, false).unwrap(),
            vec![(-1.0, 2), (-1.0, 4), (-1.0, 6)]
        );
        for native in [false, true] {
            assert_eq!(
                compare(&[1.0], &[0.0], &rows, native),
                QpOutcome::Solved(vec![1.0])
            );
        }
    }

    #[test]
    fn generated_rows_preserve_infeasibility_and_nondefinite_status() {
        let rows = SparseRows {
            dense: vec![(vec![1.0], 1.0), (vec![-1.0], 0.0)],
        };
        for native in [false, true] {
            assert_eq!(
                compare(&[1.0], &[0.0], &rows, native),
                QpOutcome::Infeasible { proven: true }
            );
            assert_eq!(
                compare(&[0.0], &[0.0], &rows, native),
                QpOutcome::NotDefinite
            );
        }
    }

    #[test]
    fn native_scan_uses_the_existing_dot_product_rounding_bound() {
        let b = f64::from_bits(1.0_f64.to_bits() + 1);
        let rows = SparseRows {
            dense: vec![(vec![1.0], b)],
        };
        let taken = vec![false; rows.slot_count()];
        let raw = rows.violated(&[1.0], 0.0, &taken, false).unwrap();
        assert_eq!(raw, vec![(1.0 - b, 0)]);
        assert!(rows.violated(&[1.0], 0.0, &taken, true).unwrap().is_empty());
        let y = [0.5];
        assert_eq!(
            rows.violated(&y, 0.0, &taken, true).unwrap(),
            vec![(violation(&[1.0], &[b], &y, 0, 1).unwrap(), 0)]
        );
    }

    /// Records the selected stable slots at each scan. Rows of the first family all
    /// constrain x >= 1; once they bind, the second family requires y - x >= 0.
    struct BlockRows {
        scans: RefCell<Vec<Vec<usize>>>,
    }

    impl QpRows for BlockRows {
        fn slot_count(&self) -> usize {
            8002
        }

        fn row(&self, slot: usize, scratch: &mut Vec<f64>) -> Result<Option<f64>> {
            if slot & 1 == 1 {
                return Ok(None);
            }
            scratch.clear();
            if slot < 4002 {
                scratch.extend_from_slice(&[1.0, 0.0]);
                Ok(Some(1.0))
            } else {
                scratch.extend_from_slice(&[-1.0, 1.0]);
                Ok(Some(0.0))
            }
        }

        fn violated(
            &self,
            y: &[f64],
            tol: f64,
            taken: &[bool],
            native: bool,
        ) -> Result<Vec<(f64, usize)>> {
            self.scans.borrow_mut().push(
                taken
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &v)| v.then_some(i))
                    .collect(),
            );
            // Independent dense scan retains the source slot identity.
            let mut out = Vec::new();
            for (slot, &selected) in taken.iter().enumerate() {
                if selected || slot & 1 == 1 {
                    continue;
                }
                let (c, b) = if slot < 4002 {
                    ([1.0, 0.0], 1.0)
                } else {
                    ([-1.0, 1.0], 0.0)
                };
                let s = if native {
                    violation(&c, &[b], y, 0, 2)?
                } else {
                    -b + c[0] * y[0] + c[1] * y[1]
                };
                if s < -tol {
                    out.push((s, slot));
                }
            }
            Ok(out)
        }
    }

    #[test]
    fn generated_working_set_preserves_two_thousand_row_blocks_and_warm_starts() {
        for native in [false, true] {
            let rows = BlockRows {
                scans: RefCell::new(Vec::new()),
            };
            let mut stats = QpStats::default();
            let result = dual_qp_source(
                &[1.0, 0.0, 0.0, 1.0],
                &[0.0, 0.0],
                &rows,
                2,
                1.0e-13,
                native,
                &mut stats,
            )
            .unwrap();
            let reference = dual_qp(
                &[1.0, 0.0, 0.0, 1.0],
                &[0.0, 0.0],
                &[1.0, 0.0, -1.0, 1.0],
                &[1.0, 0.0],
                2,
                2,
                1.0e-13,
                native,
            )
            .unwrap();
            assert_eq!(result, reference);
            let QpOutcome::Solved(y) = result else {
                panic!("feasible two-row programme");
            };
            assert!(y.iter().all(|&v| (v - 1.0).abs() <= 4.0 * f64::EPSILON));
            assert_eq!(stats.peak_rows_held, 4000);
            assert!(stats.steps > 0);
            let scans = rows.scans.borrow();
            assert_eq!(scans.len(), 3);
            assert!(scans[0].is_empty());
            assert_eq!(scans[1], (0..4000).step_by(2).collect::<Vec<_>>());
            assert_eq!(scans[2].len(), 4000);
            assert!(!scans[2].contains(&4000));
            assert_eq!(
                &scans[2][2000..],
                &(4002..8002).step_by(2).collect::<Vec<_>>()
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
