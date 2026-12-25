
    use super::*;

    fn at(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    /// Straight pieces in any order and either way round give the whole segment, the way the first
    /// one runs; a gap between them, or a piece off the line, gives none.
    #[test]
    fn segments_join_only_along_one_line_without_a_gap() {
        let whole = Some((at(0.0, 0.0), at(30.0, 40.0)));
        let (p, q) = (at(6.0, 8.0), at(18.0, 24.0));
        let first = (at(0.0, 0.0), p);
        assert_eq!(
            joined_segments(&[first, (q, at(30.0, 40.0)), (p, q)]),
            whole
        );
        // folded back over itself, as an arc seen edge on
        assert_eq!(joined_segments(&[first, (at(30.0, 40.0), p)]), whole);
        assert_eq!(
            joined_segments(&[first, (q, at(30.0, 40.0))]),
            None,
            "a gap"
        );
        assert_eq!(
            joined_segments(&[first, (p, at(18.0, 24.1))]),
            None,
            "off the line"
        );
        assert_eq!(joined_segments(&[]), None);
    }

    /// Far from the origin an end is met within the rounding of its coordinates too; 1 µm apart is
    /// two points anywhere near it.
    #[test]
    fn ends_meet_within_the_cut_and_the_rounding_of_far_coordinates() {
        assert!(meet(at(0.0, 0.0), at(1.9e-5, 0.0)));
        assert!(!meet(at(0.0, 0.0), at(1e-3, 0.0)));
        assert!(meet(at(1e6, 0.0), at(1e6 + 9e-4, 0.0)));
    }

    /// Arcs of two circles are not one arc, though they run end to end.
    #[test]
    fn arcs_of_two_circles_do_not_join() {
        let arc = |centre: Vec2, from: Vec2, to: Vec2| ArcPiece { centre, from, to };
        let origin = at(0.0, 0.0);
        let first = arc(origin, at(5.0, 0.0), at(0.0, 5.0));
        let on = arc(origin, at(0.0, 5.0), at(-5.0, 0.0));
        let want = arc(origin, at(5.0, 0.0), at(-5.0, 0.0));
        assert_eq!(joined_arcs(&[on, first]), Some(JoinedArcs::Arc(want)));
        // the same start, on a circle of radius 3 round (0, 2)
        let other = arc(at(0.0, 2.0), at(0.0, 5.0), at(-3.0, 2.0));
        assert_eq!(joined_arcs(&[first, other]), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
