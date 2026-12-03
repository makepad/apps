
    use super::*;

    /// A straight pcurve from `a` to `b`.
    fn line(a: [f64; 2], b: [f64; 2]) -> Curve2 {
        Curve2::Spline { knots: vec![0.0, 0.0, 1.0, 1.0], points: vec![a, b] }
    }

    /// #20575's loop: the cut's second piece followed round the tube the other way from the
    /// kernel's trim, a period up from it, and the seam's second use after it on the kernel's side.
    /// Both are moved a period down to run on from the cut's first piece, and the loop closes.
    #[test]
    fn a_followed_trim_a_period_off_moves_the_seam_use_after_it() {
        let l = [(0, true), (1, true), (2, true), (3, true), (1, false)];
        let mut pcs = vec![
            line([0.0, 0.0], [1.0, 0.0]),
            line([1.0, 0.0], [1.0, 0.5]),
            line([1.0, 0.5], [0.75, 0.8]),
            line([0.25, 0.6], [1.0, 0.5]),
            line([1.0, 0.0], [1.0, 0.5]),
        ];
        assert!(install([Some(1.0), None], &l, &mut pcs, 3, line([1.75, 0.8], [1.0, 0.5])).unwrap());
        assert_eq!(use_end(&l, &pcs, 3, false).unwrap(), [0.75, 0.8]);
        assert_eq!(use_end(&l, &pcs, 3, true).unwrap(), [0.0, 0.5]);
        assert_eq!(use_end(&l, &pcs, 4, true).unwrap(), [0.0, 0.0]);
        assert!(jumps([Some(1.0), None], &l, &pcs).unwrap().iter().all(|j| !j));
        // The uses before it stay as they were.
        assert_eq!(use_end(&l, &pcs, 1, false).unwrap(), [1.0, 0.0]);
    }

    /// A loop of two uses where the followed pcurve meets the use before it but ends a period from
    /// the start of the use after it (which is the use before it too): no move of the other use
    /// closes both joints, so the followed pcurve is not put in and the loop stays as it was.
    #[test]
    fn a_followed_trim_that_cannot_meet_both_neighbours_is_not_put_in() {
        let l = [(0, true), (1, true)];
        let given = vec![line([0.0, 0.0], [0.25, 1.0]), line([0.25, 1.0], [0.0, 0.0])];
        let mut pcs = given.clone();
        assert!(!install([Some(1.0), None], &l, &mut pcs, 0, line([0.0, 0.0], [-0.75, 1.0])).unwrap());
        assert_eq!(pcs, given);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
