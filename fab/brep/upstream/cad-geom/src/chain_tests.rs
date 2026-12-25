
    use super::*;

    /// Two lines meeting end to end are one stretch, a third apart is another, and a ring of
    /// three arcs' ends (each meeting the next) is one; the lengths add up whatever the count.
    #[test]
    fn a_gap_is_probed_a_quarter_of_its_length_off_its_middle() {
        // the joint ends at x = 10, the run-on starts at x = 18: the gap's middle x = 14, 2 below
        let ends = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
        let past = [[18.0, 0.0, 0.0], [40.0, 0.0, 0.0]];
        assert_eq!(
            gap_probe(&ends, &past, [0.0, 0.0, 1.0], 5.0),
            Some([14.0, 0.0, -2.0])
        );
        // no more than `most` off the line
        assert_eq!(
            gap_probe(&ends, &past, [0.0, 0.0, 1.0], 0.5),
            Some([14.0, 0.0, -0.5])
        );
        assert_eq!(gap_probe(&[], &past, [0.0, 0.0, 1.0], 5.0), None);
    }

    #[test]
    fn curves_meeting_end_to_end_are_one_stretch() {
        let ends = [
            [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]],
            [[10.0, 0.0, 0.0], [20.0, 0.0, 0.0]],
            [[30.0, 0.0, 0.0], [40.0, 0.0, 0.0]],
        ];
        assert_eq!(stretches(&ends, &[10.0, 10.0, 10.0], 1e-6), (2, 30.0));
        let ring = [
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
            [[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
        ];
        assert_eq!(stretches(&ring, &[1.0, 1.0, 2.0], 1e-6).0, 1);
        assert_eq!(stretches(&[], &[], 1e-6), (0, 0.0));
    }

    const X: [f64; 3] = [1.0, 0.0, 0.0];
    const Y: [f64; 3] = [0.0, 1.0, 0.0];

    fn line(a: [f64; 3], b: [f64; 3]) -> CurveEnds {
        let d = sub(b, a);
        let l = dot(d, d).sqrt();
        let t = times(d, 1.0 / l);
        CurveEnds {
            start: (a, t),
            end: (b, t),
        }
    }

    fn tol(_: [f64; 3]) -> f64 {
        1e-6
    }

    #[test]
    fn a_straight_run_is_walked_from_behind_to_ahead_whichever_way_each_curve_points() {
        let curves = [
            line([1.0, 0.0, 0.0], [2.0, 0.0, 0.0]),
            line([3.0, 0.0, 0.0], [2.0, 0.0, 0.0]),
            line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ];
        assert_eq!(
            tangent_chain_order(&curves, 0, 0.99, tol),
            Ok(Some(vec![(2, false), (0, false), (1, true)]))
        );
    }

    #[test]
    fn a_corner_stops_the_chain_and_a_fork_is_refused() {
        let corner = [line([0.0, 0.0, 0.0], X), line(X, [1.0, 1.0, 0.0])];
        assert_eq!(tangent_chain_order(&corner, 0, 0.99, tol), Ok(None));
        let fork = [
            line([0.0, 0.0, 0.0], X),
            line(X, [2.0, 0.0, 0.0]),
            line(X, [2.0, 1e-9, 0.0]),
        ];
        assert_eq!(tangent_chain_order(&fork, 0, 0.99, tol), Err(Branches));
        assert_eq!(tangent_chain_order(&fork, 7, 0.99, tol), Ok(None));
    }

    #[test]
    fn stopping_at_a_fork_keeps_the_run_on_both_sides_of_the_pick() {
        let curves = [
            line([-1.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            line([0.0, 0.0, 0.0], X),
            line(X, [2.0, 0.0, 0.0]),
            line([2.0, 0.0, 0.0], [3.0, 0.0, 0.0]),
            line([2.0, 0.0, 0.0], [3.0, 0.01, 0.0]),
        ];
        assert_eq!(tangent_chain_order(&curves, 1, 0.99, tol), Err(Branches));
        assert_eq!(
            tangent_chain_order_with(&curves, 1, 0.99, tol, AtBranch::Stop),
            Ok(Some(vec![(0, false), (1, false), (2, false)]))
        );
    }

    #[test]
    fn a_tangent_tail_at_the_start_of_a_loop_is_a_fork() {
        let left = [-1.0, 0.0, 0.0];
        let down = [0.0, -1.0, 0.0];
        let curves = [
            CurveEnds {
                start: (left, down),
                end: (X, Y),
            },
            CurveEnds {
                start: (X, Y),
                end: (left, down),
            },
            line(X, [1.0, 1.0, 0.0]),
        ];
        // From 0 both 1 and the tail are unused. From 1 the walk returns
        // to its start via 0, leaving only the tail for a measured path.
        assert_eq!(tangent_chain_order(&curves, 0, 0.99, tol), Err(Branches));
        assert_eq!(
            tangent_chain_order(&curves, 1, 0.99, tol),
            Ok(Some(vec![(1, false), (0, false), (2, false)]))
        );
        for i in 0..2 {
            let order = tangent_chain_order_with(&curves, i, 0.99, tol, AtBranch::Stop)
                .unwrap()
                .unwrap();
            assert_eq!(order, [(1, false), (0, false)]);
        }
    }

    #[test]
    fn a_closed_chain_starts_where_the_picked_curve_starts() {
        // a square's sides, each turning 90°: with a cos of -1 any turn continues
        let sq = [
            line([0.0; 3], X),
            line(X, [1.0, 1.0, 0.0]),
            line([1.0, 1.0, 0.0], Y),
            line(Y, [0.0; 3]),
        ];
        assert_eq!(
            tangent_chain_order(&sq, 1, -1.0, tol),
            Ok(Some(vec![(1, false), (2, false), (3, false), (0, false)]))
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
