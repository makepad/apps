
    use super::*;

    /// The circle of radius 1 whose centre lies 0.998 to the side of the line along x through
    /// the origin, which is where the line enters it: the chord is 2 sqrt(1 - 0.998^2) =
    /// 0.126428 long, and its middle, 0.998 from the centre, is inside.
    #[test]
    fn the_line_of_an_edge_leaves_a_hole_that_only_nicks_it_at_the_chord_s_end() {
        let chord = 2.0 * (1.0_f64 - 0.998 * 0.998).sqrt();
        let hole = [vec![Piece::Arc {
            center: [0.5 * chord, -0.998],
            radius: 1.0,
            start: 0.0,
            sweep: std::f64::consts::TAU,
        }]];
        // the direction's own length is the measure's unit
        for len in [1.0, 0.5] {
            let t = next_crossing(&hole, [len, 0.0], 1e-6).unwrap();
            assert!((t * len - chord).abs() < 1e-12, "{t}");
        }
        assert_eq!(in_profile(&hole, [0.5 * chord, 0.0]), Some(true));
        assert_eq!(in_profile(&hole, [0.75, 0.0]), Some(false));
        // away from the hole the line meets nothing
        assert_eq!(next_crossing(&hole, [-1.0, 0.0], 1e-6), None);
    }

    /// A 2 x 3 rectangle left through its far side, 2 along x, and never along its own side.
    #[test]
    fn a_line_leaves_a_rectangle_through_the_side_it_meets() {
        let corners = [[0.0, -1.0], [2.0, -1.0], [2.0, 2.0], [0.0, 2.0]];
        let sides: Vec<Piece> = corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .map(|(&a, &b)| Piece::Line { a, b })
            .collect();
        let t = next_crossing(&[sides], [1.0, 0.0], 1e-6).unwrap();
        assert!((t - 2.0).abs() < 1e-12, "{t}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
