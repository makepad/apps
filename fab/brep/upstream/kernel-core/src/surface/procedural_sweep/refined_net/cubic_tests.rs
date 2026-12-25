
    use super::*;

    #[test]
    fn cubic_lift_matches_the_screw_at_both_ends() {
        let tau = Ivl::from(0.2);
        let left = Ivl::from(0.2);
        let right = Ivl::from(0.6);
        let parent = Ivl::from(0.7);
        let rise = Ivl::from(-0.9);
        let two = Ivl::from(2.0);
        let ([first, _, _, last], _) = subarc(left, right, parent, tau, rise).unwrap();
        for (u, column) in [(left, first), (right, last)] {
            let expected = rise * (parent + two * atan(tau * (two * u - Ivl::from(1.0))));
            assert!((column.lift / column.weight - expected).mag() < 1e-12);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
