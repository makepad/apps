
    use super::*;

    #[test]
    fn neighbouring_cells_at_integer_limits_do_not_wrap() {
        for edge in [i64::MIN, i64::MAX] {
            let cells: Vec<_> = around([edge; 3]).collect();
            assert_eq!(cells.len(), 8);
            assert!(cells
                .iter()
                .flatten()
                .all(|&coordinate| coordinate.abs_diff(edge) <= 1));
        }
    }

    #[test]
    fn touching_edges_and_transitive_corners_are_not_independent() {
        let points = [
            [0., 0., 0.],
            [4., 0., 0.],
            [0., 4., 0.],
            [0.5, 0.0005, 0.],
            [1., 0.5, 0.],
            [0.5, 1., 0.],
        ];
        let rings = [[0, 1, 2], [3, 4, 5]];
        assert!(!resolvable_rings(
            &points,
            rings.iter().map(<[_; 3]>::as_slice),
            0.001
        ));
        assert!(resolvable_rings(
            &points,
            rings.iter().map(<[_; 3]>::as_slice),
            0.0001
        ));
        assert!(!resolvable_rings(&points, [&[0, 4, 7][..]], 0.001));
        assert_eq!(
            coincident_vertices(
                &[[0., 0., 0.], [1.5, 0., 0.], [0.8, 0., 0.], [3., 0., 0.]],
                1.
            ),
            [0, 0, 0, 3]
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
