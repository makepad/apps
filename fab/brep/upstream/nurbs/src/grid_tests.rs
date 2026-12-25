
    use super::*;

    #[test]
    fn rows_go_in_and_come_back_out() {
        // rows[i][j]: two along u, three along v.
        let rows = vec![vec![(0, 0), (0, 1), (0, 2)], vec![(1, 0), (1, 1), (1, 2)]];
        let g = Grid::from_u_rows(&rows).unwrap();
        assert_eq!(g.count(), [2, 3]);
        assert_eq!(g.cells(), &[(0, 0), (1, 0), (0, 1), (1, 1), (0, 2), (1, 2)]);
        assert_eq!(g.get(1, 2), Some(&(1, 2)));
        assert_eq!(g.get(2, 0), None);
        assert_eq!(g.into_u_rows(), rows);
        assert_eq!(Grid::row(vec![1, 2, 3]).count(), [3, 1]);
        let g = Grid::from_fn([3, 2], |i, j| (i, j)).unwrap();
        assert_eq!(g.lines().collect::<Vec<_>>(), vec![&[(0, 0), (1, 0), (2, 0)][..], &[(0, 1), (1, 1), (2, 1)][..]]);
        let t = g.transposed();
        assert_eq!(t.count(), [2, 3]);
        assert!((0..3).all(|i| (0..2).all(|j| t.get(j, i) == g.get(i, j))));
        assert!(Grid::from_fn([usize::MAX, 2], |_, _| 0).is_none());
    }

    #[test]
    fn only_rectangles_are_grids() {
        assert!(Grid::from_u_rows(&[vec![1, 2], vec![3]]).is_none());
        let empty: [Vec<u8>; 0] = [];
        assert!(Grid::from_u_rows(&empty).is_some_and(|g| g.is_empty()));
    }

    #[test]
    fn try_map_stops_at_the_first_failure() {
        assert_eq!(Grid::row(vec![1, -1, -2]).try_map(|x| if x > 0 { Ok(x) } else { Err(x) }), Err(-1));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
