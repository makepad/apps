
    use super::*;

    #[test]
    fn nonzero_contains_keeps_twice_covered_regions() {
        let square = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        let twice: Ring<_> = square.into_iter().chain(square).collect();
        assert!(!twice.contains([1.0, 1.0]));
        assert!(twice.contains_nonzero([1.0, 1.0]));
        assert!(!twice.contains_nonzero([3.0, 1.0]));
        let reversed: Ring<_> = twice.iter().rev().copied().collect();
        assert!(reversed.contains_nonzero([1.0, 1.0]));
        let cancelled: Ring<_> = square.into_iter().chain(square.into_iter().rev()).collect();
        assert!(!cancelled.contains_nonzero([1.0, 1.0]));
    }

    #[test]
    fn a_ring_closes_and_a_path_does_not() {
        assert_eq!(
            Ring::from([1, 2, 3]).edges().collect::<Vec<_>>(),
            vec![(&1, &2), (&2, &3), (&3, &1)]
        );
        assert_eq!(
            Path::from([1, 2, 3]).edges().collect::<Vec<_>>(),
            vec![(&1, &2), (&2, &3)]
        );
        assert_eq!(Path::from([1, 2, 3]).close().edges().count(), 3);
        assert_eq!(Ring::from([7]).edges().collect::<Vec<_>>(), vec![(&7, &7)]);
        assert_eq!(Path::from([7]).edges().count(), 0);
        assert_eq!(Ring::<u8>::default().edges().count(), 0);
        assert_eq!(Path::<u8>::default().edges().count(), 0);
        assert_eq!(
            Ring::from([1, 2, 3]).corners().collect::<Vec<_>>(),
            vec![(&3, &1, &2), (&1, &2, &3), (&2, &3, &1)]
        );
        assert_eq!(Ring::<u8>::default().corners().count(), 0);
    }

    #[test]
    fn a_square_encloses_its_area_and_its_inside() {
        let square = Ring::from([
            Vec2::new(0.0, 0.0),
            Vec2::new(2.0, 0.0),
            Vec2::new(2.0, 2.0),
            Vec2::new(0.0, 2.0),
        ]);
        assert_eq!(square.signed_area(), 4.0);
        assert_eq!(
            square
                .iter()
                .rev()
                .copied()
                .collect::<Ring<_>>()
                .signed_area(),
            -4.0
        );
        assert!(square.contains(Vec2::new(1.0, 1.0)));
        assert!(!square.contains(Vec2::new(3.0, 1.0)));
        let uv = Ring::from([[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]]);
        assert_eq!(uv.signed_area(), 4.0);
        let tilted = Ring::from([
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(2.0, 0.0, 1.0),
            Vec3::new(2.0, 2.0, 1.0),
            Vec3::new(0.0, 2.0, 1.0),
        ]);
        assert_eq!(tilted.area_vector(), Vec3::new(0.0, 0.0, 4.0));
        assert!(uv.contains([1.0, 1.0]) && !uv.contains([3.0, 1.0]));
        assert_eq!(
            square.bounds(),
            Aabb2 {
                min: Vec2::new(0.0, 0.0),
                max: Vec2::new(2.0, 2.0)
            }
        );
        assert!(Path::<Vec2>::default().bounds().is_empty());
    }

    /// A small ring far from the origin keeps its area: the sums run about its first point.
    #[test]
    fn a_ring_far_from_the_origin_keeps_its_area() {
        for far in [1e3, 1e5, 1e7] {
            let corners = [(0.0, 0.0), (0.01, 0.0), (0.01, 0.01), (0.0, 0.01)];
            let square = Ring::from(corners.map(|(x, y)| Vec2::new(far + x, 0.7 * far + y)));
            let area = square.signed_area();
            assert!((area - 1e-4).abs() < 1e-10, "{far}: {area}");
            let lifted = Ring::from(corners.map(|(x, y)| Vec3::new(far + x, 0.7 * far + y, far)));
            let n = lifted.area_vector();
            assert!(n.dist(Vec3::new(0.0, 0.0, 1e-4)) < 1e-10, "{far}: {n:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
