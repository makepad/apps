
    use super::in_order;

    #[test]
    fn joined_edges_share_a_turn_and_a_round_of_steps_has_none() {
        // 0 and 1 meet at a corner, 1 goes before 2, 2 before 3; 4 meets nothing
        assert_eq!(
            in_order(5, &[(0, 1)], &[(1, 2), (2, 3)]),
            Some(vec![vec![0, 1, 4], vec![2], vec![3]])
        );
        assert_eq!(in_order(2, &[(0, 1)], &[(0, 1)]), None);
        assert_eq!(in_order(3, &[], &[(0, 1), (1, 2), (2, 0)]), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
