
    use super::*;
    #[test]
    fn candidates_preserve_order_and_boundaries() {
        let points: Vec<_> = (0..1000)
            .map(|i| Point3::new(f64::from(i), 0.0, 0.0))
            .collect();
        let index = SpatialIndex::new(points.iter().copied().map(Extent3d::from_point).map(Some));
        for p in [Point3::new(500.0, 0.0, 0.0), Point3::new(500.5, 0.0, 0.0)] {
            for tol in [0.0, 0.5, 1.0, f64::NAN] {
                let expected: Vec<_> = points
                    .iter()
                    .enumerate()
                    .filter(|(_, q)| p.closer_than(tol, **q))
                    .map(|(i, _)| i)
                    .collect();
                let candidates = index.near_point(p, tol);
                assert!(expected.iter().all(|x| candidates.contains(x)));
                assert!(candidates.windows(2).all(|x| x[0] < x[1]));
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
