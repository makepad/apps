
    use super::Quadric;

    #[test]
    fn area_weighted_distance_and_accumulation() {
        // Area 3, plane z=2; distance 4 produces 3*4² = 48.
        let q = Quadric::from_triangle([0.0, 0.0, 2.0], [3.0, 0.0, 2.0], [0.0, 2.0, 2.0]).unwrap();
        let zero = Quadric::default();
        assert_eq!(q.evaluate_pair_at(&zero, [1.0, 1.0, 2.0]), Some(0.0));
        assert_eq!(q.evaluate_pair_at(&zero, [1.0, 1.0, 6.0]), Some(48.0));
        assert_eq!(q.evaluate_pair_at(&q, [1.0, 1.0, 6.0]), Some(96.0));
        assert_eq!(
            q.merge(&q)
                .unwrap()
                .evaluate_pair_at(&zero, [1.0, 1.0, 6.0]),
            Some(96.0)
        );
        let reversed =
            Quadric::from_triangle([0.0, 0.0, 2.0], [0.0, 2.0, 2.0], [3.0, 0.0, 2.0]).unwrap();
        assert_eq!(
            reversed.evaluate_pair_at(&zero, [1.0, 1.0, 6.0]),
            Some(48.0)
        );
    }

    #[test]
    fn common_local_origin_removes_large_world_translation() {
        let origin = [1.0e12, -1.0e12, 1.0e12];
        let local = |p: [f64; 3]| [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]];
        let q = Quadric::from_triangle(
            local(origin),
            local([origin[0] + 3.0, origin[1], origin[2]]),
            local([origin[0], origin[1] + 2.0, origin[2]]),
        )
        .unwrap();
        assert_eq!(
            q.evaluate_pair_at(
                &Quadric::default(),
                local([origin[0], origin[1], origin[2] + 4.0])
            ),
            Some(48.0)
        );
    }

    #[test]
    fn rejects_degenerate_nonfinite_and_overflow() {
        assert!(Quadric::from_triangle([0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]).is_none());
        assert!(
            Quadric::from_triangle([f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
                .is_none()
        );
        assert!(
            Quadric::from_triangle([0.0; 3], [f64::MAX, 0.0, 0.0], [0.0, f64::MAX, 0.0]).is_none()
        );
        let q = Quadric::from_triangle([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]).unwrap();
        assert!(q.evaluate_pair_at(&q, [0.0, 0.0, f64::MAX]).is_none());
        assert!(q.evaluate_pair_at(&q, [f64::INFINITY, 0.0, 0.0]).is_none());
        assert!(Quadric([f64::MAX; 10])
            .merge(&Quadric([f64::MAX; 10]))
            .is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
