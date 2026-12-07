
    use super::*;
    #[test]
    fn spatial_pruning_never_removes_a_native_closer_than_match() {
        let values = [
            0.0,
            f64::from_bits(1),
            1e-300,
            1e-7,
            1.0,
            f64::from_bits(1.0_f64.to_bits() + 1),
            1e100,
            1e300,
            f64::MAX,
            f64::INFINITY,
            f64::NAN,
        ];
        let points: Vec<_> = values
            .iter()
            .flat_map(|&v| [Point3::new(v, 0.0, 0.0), Point3::new(-v, v, v)])
            .collect();
        let index = SpatialIndex::new(points.iter().copied().map(Extent3d::from_point).map(Some));
        for &p in &points {
            for tolerance in values {
                let candidates = index.near_point(p, tolerance);
                for (i, &q) in points.iter().enumerate() {
                    if p.closer_than(tolerance, q) {
                        assert!(candidates.contains(&i), "p={p:?} q={q:?} tol={tolerance}");
                    }
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
