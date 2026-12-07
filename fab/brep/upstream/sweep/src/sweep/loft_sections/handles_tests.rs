
    use super::*;

    /// A square's outline measures its sides and closes; a point beside a side is placed at its
    /// foot on that side.
    #[test]
    fn a_square_outline_is_measured_and_a_point_placed_on_it() {
        let square = [
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.0, 0.0, 0.0],
        ];
        let (lengths, closed) = outline_lengths(&square);
        assert_eq!(lengths, vec![0.0, 2.0, 4.0, 6.0, 8.0]);
        assert!(closed);
        assert!((outline_place(&square, &lengths, [2.5, 1.5, 0.3]) - 3.5).abs() < 1e-12);
        let (open, closes) = outline_lengths(&square[..3]);
        assert_eq!(open, vec![0.0, 2.0, 4.0]);
        assert!(!closes);
    }

    /// With no kernel frame, the arrows stand along the outline's normal turned towards the
    /// other end and turn towards the outside of the section; the pointer's angle is 0 on the
    /// side direction and -90 degrees up the strength arrow.
    #[test]
    fn arrows_without_a_frame_stand_on_the_section_and_turn_outward() {
        let square = vec![
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
            [-1.0, -1.0, 0.0],
        ];
        let (lengths, _) = outline_lengths(&square);
        let given = EndArrowsGiven {
            foot: [0.0, -1.0, 0.0],
            other: Some([0.0, 0.0, -5.0]),
            outline: square,
            lengths,
            ..EndArrowsGiven::default()
        };
        let arrows = end_arrows(&given).expect("arrows");
        assert_eq!(arrows.direction, [0.0, 0.0, -1.0]);
        let side = arrows.side.expect("side");
        assert!(side[0].abs() < 1e-12 && (side[1] + 1.0).abs() < 1e-12 && side[2].abs() < 1e-12);
        let looking = [1.0, 0.0, 0.0];
        let at = |p: [f64; 3]| {
            arrow_angle(
                [p[0] - 10.0, p[1], p[2]],
                looking,
                given.foot,
                arrows.direction,
                side,
            )
        };
        assert!(at([0.0, -2.0, 0.0]).expect("on the side").abs() < 1e-9);
        assert!((at([0.0, -1.0, -1.0]).expect("up the arrow") + 90.0).abs() < 1e-9);
        let along = arrow_angle(
            [0.0; 3],
            [0.0, 1.0, 0.0],
            given.foot,
            arrows.direction,
            side,
        );
        assert_eq!(along, None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
