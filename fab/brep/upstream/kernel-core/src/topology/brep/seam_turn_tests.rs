
    #![allow(clippy::unwrap_used)]

    use super::{covering_arc, widest_gap, TURN};

    /// The arc round three angles is the turn less the widest gap between them, from the
    /// angle after the gap; across the start of the turn it starts before it.
    #[test]
    fn the_covering_arc_skips_the_widest_gap() {
        let (s, w) = covering_arc(&mut [1.0, 1.5, 2.0]).unwrap();
        assert!(
            (s - 1.0).abs() < 1e-12 && (w - 1.0).abs() < 1e-12,
            "{s} {w}"
        );
        let (s, w) = covering_arc(&mut [0.1, TURN - 0.2]).unwrap();
        assert!(
            (s - (TURN - 0.2)).abs() < 1e-12 && (w - 0.3).abs() < 1e-12,
            "{s} {w}"
        );
    }

    /// Two arcs leave two gaps: the wider one is found, also when an arc runs past a turn;
    /// arcs that cover the turn leave none.
    #[test]
    fn the_widest_gap_between_arcs() {
        // [1, 1.5] and [3, 3.5] leave [1.5, 3] and [3.5, 1 + 2 pi]
        let (s, w) = widest_gap(&mut [(1.0, 0.5), (3.0, 0.5)]).unwrap();
        assert!(
            (s - 3.5).abs() < 1e-12 && (w - (TURN - 2.5)).abs() < 1e-12,
            "{s} {w}"
        );
        let (s, w) = widest_gap(&mut [(TURN - 0.5, 1.0), (2.0, 0.5)]).unwrap();
        assert!(
            (s - 2.5).abs() < 1e-12 && (w - (TURN - 3.0)).abs() < 1e-12,
            "{s} {w}"
        );
        assert!(widest_gap(&mut [(0.0, 4.0), (3.5, 3.0)]).is_none());
        // an arc from just under the turn on past its start covers what follows the start
        let (s, w) = widest_gap(&mut [(0.5, 0.1), (TURN - 0.1, 2.0)]).unwrap();
        assert!(
            (s - 1.9).abs() < 1e-12 && (w - (TURN - 2.0)).abs() < 1e-12,
            "{s} {w}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
