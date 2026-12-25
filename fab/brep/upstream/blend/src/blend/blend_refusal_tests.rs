
    use super::*;
    use crate::surface::plane::Plane;

    #[test]
    fn hull_within_wall_band_rejects_interior_excursion_even_when_ends_and_mid_fit() {
        let k = Kernel::new(&crate::kernel::KernelOptions::default());
        // Plane y = 0, round radius r = 5.0.
        let plane = Surface::from(Plane::from_normal(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ));
        // Control points whose endpoints and midpoint stay at y <= 1, while one interior control
        // point leaves the r = 5 band (y = 8 > 5): must be rejected.
        let excursion = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 8.0, 0.0),
            Point3::new(2.0, 0.5, 0.0),
            Point3::new(3.0, 0.0, 0.0),
        ];
        assert!(!hull_within_wall_band(&k, &excursion, &plane, 5.0, 1e-5).unwrap());

        // Control polygon entirely within y <= 3.3 <= 5.0: accepted.
        let contained = [
            Point3::new(0.0, 3.3, 0.0),
            Point3::new(2.0, 0.0, 0.0),
            Point3::new(5.5, 0.0, 0.0),
        ];
        assert!(hull_within_wall_band(&k, &contained, &plane, 5.0, 1e-5).unwrap());
        // Same polygon at r = 2.0 (< 3.3): rejected.
        assert!(!hull_within_wall_band(&k, &contained, &plane, 2.0, 1e-5).unwrap());
    }

    fn quick_find_reference(len: usize, merges: &[(usize, usize)]) -> Vec<usize> {
        let mut chains: Vec<usize> = (0..len).collect();
        for &(i, j) in merges {
            if let (Some(&keep), Some(&gone)) = (chains.get(i), chains.get(j)) {
                for c in &mut chains {
                    if *c == gone {
                        *c = keep;
                    }
                }
            }
        }
        chains
    }

    #[test]
    fn chain_dsu_matches_quick_find_bit_for_bit() {
        let small_cases: &[(usize, &[(usize, usize)])] = &[
            (0, &[]),
            (1, &[]),
            (6, &[(0, 1), (1, 2), (3, 4), (4, 5), (2, 3)]),
            (8, &[(7, 6), (5, 4), (6, 4), (0, 2), (2, 4), (1, 1), (4, 0)]),
            (
                10,
                &[(0, 5), (2, 7), (5, 2), (9, 8), (8, 7), (1, 3), (3, 1)],
            ),
        ];
        for &(len, merges) in small_cases {
            let expected = quick_find_reference(len, merges);
            let mut dsu = ChainDsu::new(len);
            for &(i, j) in merges {
                dsu.union_keep_first(i, j);
            }
            assert_eq!(dsu.finish(), expected, "len={len}, merges={merges:?}");
        }

        // Large chain parity check (n = 2000) alternating merge directions.
        let n = 2000_usize;
        let merges: Vec<(usize, usize)> = (0..n.saturating_sub(1))
            .map(|i| if i % 3 == 0 { (i + 1, i) } else { (i, i + 1) })
            .collect();
        let expected = quick_find_reference(n, &merges);
        let mut dsu = ChainDsu::new(n);
        for &(i, j) in &merges {
            dsu.union_keep_first(i, j);
        }
        assert_eq!(dsu.finish(), expected, "parity mismatch at n={n}");
    }

    #[test]
    fn chains_among_and_tangent_chain_preserve_behavior_on_box() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0)
                .unwrap();
        let edges = crate::topology::brep::p1::edges(&b, None).unwrap();
        let tangency = 0.25;
        let chains = chains_among(&k, &mut b, &edges, tangency).unwrap();
        assert_eq!(chains.len(), edges.len());
        // Sharp box edges do not run on tangentially into one another.
        assert_eq!(chains, (0..edges.len()).collect::<Vec<_>>());
        // Duplicate edge in slice preserves distinct indices and completes cleanly.
        let dup = vec![edges[0], edges[0], edges[1]];
        assert_eq!(chains_among(&k, &mut b, &dup, tangency).unwrap().len(), 3);
        // Deduplicating tangent_chain seed preserves order.
        let tc = tangent_chain(&k, &mut b, &[edges[0], edges[0], edges[1]], tangency).unwrap();
        assert_eq!(tc, vec![edges[0], edges[1]]);
        assert_eq!(continuation(&k, &mut b, &edges, tangency).unwrap(), None);
        assert_eq!(
            chain_continuation(&k, &mut b, &edges, tangency).unwrap(),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
