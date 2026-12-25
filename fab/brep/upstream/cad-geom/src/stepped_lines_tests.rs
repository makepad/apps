
    use super::*;
    use crate::profile::Seg2Geom;

    const X: [f64; 3] = [1.0, 0.0, 0.0];

    fn stretch(from: f64, to: f64, aside: f64) -> Stretch {
        Stretch {
            span: [from, to],
            offset: [0.0, aside, 0.0],
        }
    }

    #[test]
    fn lines_change_between_stretches_on_different_ones() {
        // A wall on one line from 0 to 40 and 80 to 120, and 3.5 aside from 40 to 80.
        let wall = [
            stretch(80.0, 120.0, 0.0),
            stretch(0.0, 40.0, 0.0),
            stretch(40.0, 80.0, 3.5),
        ];
        assert_eq!(line_changes(&wall, 1e-4), Some(vec![40.0, 80.0]));
        // A gap from 30 to 50: the change is halfway across it, at 40.
        let apart = [stretch(0.0, 30.0, 0.0), stretch(50.0, 80.0, 3.5)];
        assert_eq!(line_changes(&apart, 1e-4), Some(vec![40.0]));
        // One line, overlapping or not: no change.
        let one = [stretch(0.0, 50.0, 1.0), stretch(40.0, 80.0, 1.0)];
        assert_eq!(line_changes(&one, 1e-4), Some(Vec::new()));
        // Side by side from 40 to 50 on two lines: neither gives way.
        let beside = [stretch(0.0, 50.0, 0.0), stretch(40.0, 80.0, 3.5)];
        assert_eq!(line_changes(&beside, 1e-4), None);
    }

    #[test]
    fn a_stretch_and_an_offset_are_read_along_and_across_the_line() {
        let points = [[10.0, 5.0, 0.0], [4.0, 9.0, 0.0], [7.0, 0.0, 2.0]];
        assert_eq!(span_on_line(&points, [1.0, 0.0, 0.0], X), Some([3.0, 9.0]));
        assert_eq!(span_on_line(&[], [0.0; 3], X), None);
        let off = offset_from_line([7.0, 3.5, 2.0], [1.0, 0.0, 2.0], X);
        assert_eq!(off, [0.0, 3.5, 0.0]);
        assert!(same_direction(X, [-1.0, 0.0, 0.0]));
        assert!(!same_direction(X, [0.0, 1.0, 0.0]));
        assert_eq!(ahead([1.0, 2.0, 3.0], X), [2.0, 2.0, 3.0]);
        assert!(spans_overlap([0.0, 41.0], [40.0, 80.0], 1e-4));
        assert!(!spans_overlap([0.0, 40.0], [40.0, 80.0], 1e-4));
    }

    #[test]
    fn a_move_passes_a_cut_it_starts_on_or_crosses_not_one_it_ends_on() {
        // A cut at 60. A rib from 59 to 62 is halfway at 60.5: its side at 59 passes the cut, the
        // one at 62 stops short of it.
        let passes = |from, to| cut_in_the_way(from, to, &[20.0, 60.0], 1e-4);
        assert!(passes(59.0, 60.5));
        assert!(!passes(62.0, 60.5));
        // A rib from 60 to 63, and one from 57 to 60: the side on the cut leaves it.
        assert!(passes(60.0, 61.5) && passes(60.0, 58.5));
        // A rib from 58.5 to 61.5: both sides end on the cut.
        assert!(!passes(58.5, 60.0) && !passes(61.5, 60.0));
        // A side that does not move along the cuts' line, on a cut or not.
        assert!(!passes(60.0, 60.0) && !passes(30.0, 30.0));
        assert_eq!(
            nearest_on_line([7.0, 3.5, 2.0], [1.0, 0.0, 0.0], X),
            [7.0, 0.0, 0.0]
        );
    }

    #[test]
    fn strips_run_either_side_of_the_line_between_the_cuts() {
        // Along +y from (2, 0), cut 4 along, 10 to either side: y from -6 to 4 and 4 to 14.
        let strips = cut_strips(Vec2::new(2.0, 0.0), Vec2::new(2.0, 1.0), &[4.0], 10.0);
        let corners: Vec<Vec<Vec2>> = strips
            .iter()
            .map(|r| r.outer.segs.iter().map(Seg2Geom::start).collect())
            .collect();
        let box_of = |lo: f64, hi: f64| {
            vec![
                Vec2::new(12.0, lo),
                Vec2::new(12.0, hi),
                Vec2::new(-8.0, hi),
                Vec2::new(-8.0, lo),
            ]
        };
        assert_eq!(corners, vec![box_of(-6.0, 4.0), box_of(4.0, 14.0)]);
        assert!(cut_strips(Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), &[], 10.0).is_empty());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
