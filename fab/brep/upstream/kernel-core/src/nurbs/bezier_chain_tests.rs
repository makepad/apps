
    use super::*;

    /// Four Bézier pieces given loose: three that run on smoothly, one of them backwards and
    /// out of order, and one that leaves their end round a corner. The three make one chain in
    /// order, the backwards one turned; the corner piece is a chain of its own. A piece that is
    /// one point has no way out and stays alone too.
    #[test]
    fn bezier_chains_follow_the_pieces_that_run_on_and_stop_at_corners() {
        // A smooth run along y = 0 then curving up: a, b, c, each leaving the way the last arrives.
        let a = vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [3.0, 0.0]];
        let b = vec![[3.0, 0.0], [4.0, 0.0], [5.0, 1.0], [5.0, 2.0]];
        let c = vec![[5.0, 2.0], [5.0, 3.0], [4.0, 4.0], [3.0, 4.0]];
        let back = |p: &Vec<[f64; 2]>| p.iter().rev().copied().collect::<Vec<_>>();
        // Round a corner at a's start: it leaves along y, a arrives there along x.
        let corner = vec![[0.0, 0.0], [0.0, 1.0], [0.0, 2.0], [0.0, 3.0]];
        let point = vec![[9.0, 9.0]; 4];
        let pieces = vec![c.clone(), corner, back(&b), a, point];
        let mut found = chains(&pieces, 1e-9);
        found.sort();
        assert_eq!(
            found,
            vec![
                vec![(1, false)],
                vec![(3, false), (2, true), (0, false)],
                vec![(4, false)]
            ],
            "{found:?}"
        );
        // Ends a little apart, within the tolerance, still meet; past it they do not.
        let mut c_off = c;
        c_off[0] = [5.0, 2.0 + 1e-7];
        c_off[1] = [5.0, 3.0 + 1e-7];
        assert_eq!(
            chains(&[b.clone(), c_off.clone()], 1e-6),
            vec![vec![(0, false), (1, false)]]
        );
        assert_eq!(chains(&[b, c_off], 1e-9).len(), 2);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
