
    use super::*;
    use std::f64::consts::FRAC_PI_2;

    /// A 40 × 40 board from (-20, 0) to (20, 40): its bottom edge lies on y = 0.
    fn board() -> Vec<Vec<[f64; 2]>> {
        vec![vec![[-20.0, 0.0], [20.0, 0.0], [20.0, 40.0], [-20.0, 40.0]]]
    }

    #[test]
    fn a_slot_reaches_the_edge_by_its_own_shape_not_its_widest_circle() {
        // A 4 × 0.5 slot centred 1 mm from the edge: lying along the edge it keeps 0.75 mm clear;
        // standing across it, its end runs 1 mm past the edge.
        assert!(!hole_reaches_loops([0.0, 1.0], [4.0, 0.5], 0.0, &board()));
        assert!(hole_reaches_loops(
            [0.0, 1.0],
            [4.0, 0.5],
            FRAC_PI_2,
            &board()
        ));
        // The same slot given as 0.5 wide and 4 across stands across the edge at angle 0.
        assert!(hole_reaches_loops([0.0, 1.0], [0.5, 4.0], 0.0, &board()));
    }

    #[test]
    fn a_round_hole_reaches_an_edge_it_touches() {
        assert!(hole_reaches_loops([0.0, 0.5], [1.0, 1.0], 0.0, &board()));
        assert!(!hole_reaches_loops([0.0, 0.51], [1.0, 1.0], 0.0, &board()));
        // Past a corner the nearest point is the corner itself.
        assert!(hole_reaches_loops([20.3, -0.3], [1.0, 1.0], 0.0, &board()));
        assert!(!hole_reaches_loops([20.4, -0.4], [1.0, 1.0], 0.0, &board()));
    }

    #[test]
    fn a_slot_whose_middle_crosses_an_edge_reaches_it() {
        // Both ends are 2 mm from the edge, on either side of it.
        assert!(hole_reaches_loops(
            [0.0, 0.0],
            [4.0, 0.1],
            FRAC_PI_2,
            &board()
        ));
    }

    #[test]
    fn a_hole_in_the_middle_of_the_board_reaches_nothing() {
        assert!(!hole_reaches_loops([0.0, 20.0], [3.2, 3.2], 0.0, &board()));
        assert!(!hole_reaches_loops([0.0, 20.0], [3.2, 3.2], 0.0, &[]));
    }

    #[test]
    fn hostile_input_reaches_nothing() {
        assert!(!hole_reaches_loops(
            [f64::NAN, 1.0],
            [1.0, 1.0],
            0.0,
            &board()
        ));
        assert!(!hole_reaches_loops(
            [0.0, 0.5],
            [f64::INFINITY, 1.0],
            0.0,
            &board()
        ));
        assert!(!hole_reaches_loops([0.0, 0.5], [-1.0, 1.0], 0.0, &board()));
        assert!(!hole_reaches_loops(
            [0.0, 0.5],
            [1.0, 1.0],
            f64::NAN,
            &board()
        ));
        let broken = vec![vec![[f64::NAN, 0.0], [20.0, 0.0]], vec![], vec![[0.0, 0.0]]];
        assert!(!hole_reaches_loops([0.0, 20.0], [1.0, 1.0], 0.0, &broken));
    }

    #[test]
    fn a_point_is_on_a_hole_wall_at_the_holes_radius() {
        // A round 1 mm hole: its wall is 0.5 from the centre, in any direction.
        assert!(on_hole_wall([2.0, 3.0], [1.0, 1.0], 0.0, [2.5, 3.0]));
        assert!(on_hole_wall([2.0, 3.0], [1.0, 1.0], 0.0, [2.0, 2.5]));
        assert!(!on_hole_wall([2.0, 3.0], [1.0, 1.0], 0.0, [2.0, 3.0]));
        assert!(!on_hole_wall([2.0, 3.0], [1.0, 1.0], 0.0, [2.6, 3.0]));
        // A 4 × 1 slot along +Y: its straight sides are 0.5 from the Y axis, its ends 2 from the centre.
        assert!(on_hole_wall([0.0, 0.0], [4.0, 1.0], FRAC_PI_2, [0.5, 1.0]));
        assert!(on_hole_wall([0.0, 0.0], [4.0, 1.0], FRAC_PI_2, [0.0, -2.0]));
        assert!(!on_hole_wall([0.0, 0.0], [4.0, 1.0], FRAC_PI_2, [2.0, 0.0]));
        // A chord's middle, just inside the round end, is within the slack.
        assert!(on_hole_wall(
            [0.0, 0.0],
            [4.0, 1.0],
            FRAC_PI_2,
            [0.0, 1.998]
        ));
        assert!(!on_hole_wall([f64::NAN, 0.0], [1.0, 1.0], 0.0, [0.5, 0.0]));
        assert!(!on_hole_wall(
            [0.0, 0.0],
            [1.0, 1.0],
            0.0,
            [f64::INFINITY, 0.0]
        ));
    }

    #[test]
    fn a_side_is_on_a_hole_wall_only_when_all_of_it_is() {
        // A 2 mm hole 1.001 from the edge y = 0: the edge's middle (0, 0) is 0.001 off its wall,
        // but the edge's ends are not on it.
        let edge = [[-20.0, 0.0], [0.0, 0.0], [20.0, 0.0]];
        assert!(!side_on_hole_wall(
            [0.0, -1.001],
            [2.0, 2.0],
            0.0,
            &edge,
            0.02
        ));
        // A 1 mm half-hole cut as chords of 0.02 mm sag: a 30° chord's middle is 0.017 inside.
        let (a, b) = (15_f64.to_radians(), 45_f64.to_radians());
        let (p, q) = (
            [0.5 * det::cos(a), 0.5 * det::sin(a)],
            [0.5 * det::cos(b), 0.5 * det::sin(b)],
        );
        let chord = [p, [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5], q];
        assert!(side_on_hole_wall([0.0, 0.0], [1.0, 1.0], 0.0, &chord, 0.02));
        assert!(!side_on_hole_wall([0.0, 0.0], [1.0, 1.0], 0.0, &chord, 0.0));
        assert!(!side_on_hole_wall([0.0, 0.0], [1.0, 1.0], 0.0, &[], 0.02));
        assert!(!side_on_hole_wall(
            [0.0, 0.0],
            [1.0, 1.0],
            0.0,
            &chord,
            f64::NAN
        ));
    }

    #[test]
    fn direction_angle_is_anticlockwise_from_x() {
        assert_eq!(direction_angle([1.0, 1.0], [2.0, 1.0]), 0.0);
        assert!((direction_angle([0.0, 0.0], [0.0, 3.0]) - FRAC_PI_2).abs() < 1e-15);
        assert!((direction_angle([0.0, 0.0], [-1.0, 0.0]) - std::f64::consts::PI).abs() < 1e-15);
        assert_eq!(direction_angle([1.0, 1.0], [1.0, 1.0]), 0.0);
        assert_eq!(direction_angle([0.0, 0.0], [f64::NAN, 1.0]), 0.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
