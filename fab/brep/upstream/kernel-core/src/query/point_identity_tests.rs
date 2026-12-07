
    use super::*;

    #[test]
    fn ordered_moves_are_distinct_from_permutations_and_ambiguous_matches() {
        let old: Vec<_> = (0..20_000).map(|i| Vec2::new(f64::from(i), 0.0)).collect();
        let new: Vec<_> = old.iter().map(|p| Vec2::new(p.x, 1e-8)).collect();
        assert!(ordered_nearby_points(&old, &new, 1e-6, 100_000).unwrap());
        assert!(!ordered_nearby_points(&old, &new, 1e-6, 0).unwrap());
        let old = [Vec2::new(0.0, 0.0), Vec2::new(2e-8, 0.0)];
        assert!(!ordered_nearby_points(&old, &[old[1], old[0]], 1e-6, 100).unwrap());
        assert!(!ordered_nearby_points(&old, &[Vec2::new(1e-8, 0.0); 2], 1e-6, 100).unwrap());
        assert!(ordered_nearby_points(&old, &old, f64::NAN, 100).is_err());
    }

    #[test]
    fn translated_small_relative_moves_keep_a_bounded_unique_match() {
        for (offset, step, displacement) in [(1_000.0, 1.0, 1e-5), (100_000.0, 0.01, 1e-5)] {
            let old: Vec<_> = (0..20_000)
                .map(|i| Vec2::new(offset + f64::from(i) * step, offset))
                .collect();
            let new: Vec<_> = old
                .iter()
                .map(|p| Vec2::new(p.x + displacement, p.y))
                .collect();
            // The relative allowance includes many neighbours at the large offset;
            // a search over that allowance would exhaust this budget.
            assert!(ordered_nearby_points(&old, &new, 1e-6, 20_000).unwrap());
            assert!(!ordered_nearby_points(&old, &new, 1e-6, 19_999).unwrap());
        }
        let old = [
            Vec2::new(100_000.0, 100_000.0),
            Vec2::new(100_000.001, 100_000.0),
        ];
        assert!(!ordered_nearby_points(&old, &[old[1], old[0]], 1e-6, 100).unwrap());
    }

    #[test]
    fn overflowing_identity_arithmetic_refuses() {
        let old = [Vec2::new(f64::MAX, 0.0)];
        let new = [Vec2::new(-f64::MAX, 0.0)];
        assert!(!ordered_nearby_points(&old, &new, 1e-6, 100).unwrap());
        assert!(!ordered_nearby_points(&old, &old, 2.0, 100).unwrap());
        let old = [Vec2::new(f64::MAX, f64::MAX)];
        assert!(!ordered_nearby_points(&old, &old, 1e-6, 100).unwrap());
        // Both axis windows include the other point, whose diagonal distance overflows.
        let old = [Vec2::new(0.0, 0.0), Vec2::new(-1.3e308, -1.3e308)];
        let new = [Vec2::new(6.5e307, 0.0), Vec2::new(-1.3e308, -1.3e308)];
        assert!(!ordered_nearby_points(&old, &new, 1.0, 100).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
