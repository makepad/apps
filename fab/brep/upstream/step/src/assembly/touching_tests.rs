
    use super::*;

    fn all(_: (usize, usize), _: (usize, usize)) -> bool {
        true
    }

    /// The vertices a walk passes, in order.
    fn route(starts: &[Vec<u32>], walk: &[(usize, usize)]) -> Vec<u32> {
        walk.iter().map(|&(l, k)| starts[l][k]).collect()
    }

    /// A hole that touches the outer loop at one vertex is walked between the two outer uses
    /// that meet there, from its use that starts at the vertex.
    #[test]
    fn a_hole_touching_the_outer_loop_is_walked_at_the_vertex() {
        let starts = vec![vec![1, 2, 3, 4], vec![7, 3, 8]];
        let joins = join(&starts, Some(0), &[true, true], &all);
        assert_eq!(joins.walks, vec![(0, vec![(0, 0), (0, 1), (1, 1), (1, 2), (1, 0), (0, 2), (0, 3)])]);
        assert_eq!(route(&starts, &joins.walks[0].1), [1, 2, 3, 8, 7, 3, 4]);
        assert_eq!(joins.gone, [false, true]);
        assert!(joins.left.is_empty());
        // The outer loop stays whichever is written first, and loops apart stay as written.
        let starts = vec![vec![7, 3, 8], vec![20, 21], vec![1, 2, 3, 4]];
        let joins = join(&starts, Some(2), &[true; 3], &all);
        assert_eq!(joins.walks, vec![(2, vec![(2, 0), (2, 1), (0, 1), (0, 2), (0, 0), (2, 2), (2, 3)])]);
        assert_eq!(joins.gone, [true, false, false]);
    }

    /// Loops that touch as a chain (the outer loop, a hole on it, a hole on that hole) are one
    /// loop; two holes that touch away from the outer loop are one inner loop, the first.
    #[test]
    fn loops_that_touch_as_a_tree_are_one_loop() {
        let starts = vec![vec![1, 2, 3], vec![2, 5, 6], vec![6, 9]];
        let joins = join(&starts, Some(0), &[true; 3], &all);
        assert_eq!(joins.walks.len(), 1);
        assert_eq!(route(&starts, &joins.walks[0].1), [1, 2, 5, 6, 9, 6, 2, 3]);
        assert_eq!(joins.gone, [false, true, true]);
        let starts = vec![vec![1, 2, 3], vec![10, 11], vec![11, 12]];
        let joins = join(&starts, Some(0), &[true; 3], &all);
        assert_eq!(joins.walks, vec![(1, vec![(1, 0), (2, 0), (2, 1), (1, 1)])]);
        assert_eq!(joins.gone, [false, false, true]);
    }

    /// What is not one loop is left as written, with the vertices it touches at: two loops that
    /// touch at two vertices, a ring of three loops, three passes at one vertex, a loop that
    /// runs the wrong way, and two uses a period apart; a loop joined to any of them too.
    #[test]
    fn loops_that_cut_the_face_or_meet_three_at_a_vertex_are_left() {
        let none = |joins: &Joins, left: &[u32]| {
            assert!(joins.walks.is_empty(), "{joins:?}");
            assert!(joins.gone.iter().all(|g| !g), "{joins:?}");
            assert_eq!(joins.left, left);
        };
        none(&join(&[vec![1, 2, 3, 4], vec![2, 9, 4]], Some(0), &[true; 2], &all), &[2, 4]);
        none(&join(&[vec![1, 2, 3], vec![2, 5, 6], vec![6, 3]], Some(0), &[true; 3], &all), &[2, 3, 6]);
        none(&join(&[vec![1, 2, 3], vec![2, 5], vec![2, 6]], Some(0), &[true; 3], &all), &[2]);
        none(&join(&[vec![1, 2, 3], vec![2, 5], vec![5, 6]], Some(0), &[true, true, false], &all), &[2, 5]);
        none(&join(&[vec![1, 2, 3], vec![2, 5]], Some(0), &[true; 2], &|_, _| false), &[2]);
        // A loop through one of its own vertices twice (a seam's ends) touches no other loop.
        none(&join(&[vec![1, 2, 1, 3], vec![7, 8]], Some(0), &[true; 2], &all), &[]);
        // Beside loops left as written, others are still joined.
        let joins = join(&[vec![1, 2, 3, 4], vec![2, 9, 4], vec![20, 21], vec![21, 22]], Some(0), &[true; 4], &all);
        assert_eq!(joins.walks, vec![(2, vec![(2, 0), (3, 0), (3, 1), (2, 1)])]);
        assert_eq!(joins.left, [2, 4]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
