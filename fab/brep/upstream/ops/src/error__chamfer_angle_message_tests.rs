
    use super::{EdgeCloses, Error, OffsetRefusal};

    #[test]
    fn a_too_large_chamfer_angle_is_worded_in_degrees() {
        let e = Error::ChamferAngleTooLarge {
            edge: 1,
            angle: 100.0 * std::f64::consts::PI / 180.0,
            largest: std::f64::consts::FRAC_PI_2,
        };
        assert_eq!(
            e.to_string(),
            "the chamfer angle 100° runs past the other face: below 90° fits"
        );
    }

    /// The limit is rounded down: 89.996° fits, and must not be shown as "below 90°".
    #[test]
    fn the_limit_is_rounded_down_not_to_the_nearest() {
        let e = Error::ChamferAngleTooLarge {
            edge: 1,
            angle: 100.0 * std::f64::consts::PI / 180.0,
            largest: 89.996 * std::f64::consts::PI / 180.0,
        };
        assert!(e.to_string().ends_with("below 89.99° fits"), "{e}");
    }

    /// DM-1.1: a refused move says where the edge closes, rounded to nearest, and the bound a
    /// move below keeps it, rounded down so it never reads past the bound: of the slide in mm and
    /// of the turn in degrees. 0.4 rad is 22.918311...°, 0.3 rad 17.188733...°.
    #[test]
    fn an_edge_that_closes_names_the_slide_and_the_turn_the_move_gets_to() {
        let closes = |distance: f64, moved: [f64; 2]| EdgeCloses {
            edge: 7,
            faces: [2, 5],
            middle: [10.0, 0.0, 7.5],
            at: [0.75, 0.75],
            moved,
            distance,
            turned: [0.3, 0.3],
            angle: 0.4,
        };
        let words = |distance, moved| {
            OffsetRefusal::EdgeVanishes {
                closes: Some(Box::new(closes(distance, moved))),
            }
            .to_string()
        };
        assert_eq!(
            words(20.0, [15.0, 15.0]),
            "an edge closes to nothing: the edge through (10, 0, 7.5), between faces 2 and 5, \
             closes when the move reaches 15 mm of its 20 mm and 17.19° of its 22.92° turn (a \
             move below 15 mm and 17.18° keeps it)"
        );
        // a move that only turns says only the turn
        let turn = words(0.0, [0.0, 0.0]);
        assert!(
            turn.contains("reaches 17.19° of its 22.92° turn (a move below 17.18° keeps it)"),
            "{turn}"
        );
        // the bound is cut on the exact value: just below a six-decimal boundary it stays below
        for (moved, at, below) in [
            ([15.123_456_7, 15.123_456_8], "15.123457", "15.123456"),
            (
                [15.123_455_999_5, 15.123_455_999_6],
                "15.123456",
                "15.123455",
            ),
        ] {
            let w = words(20.5, moved);
            assert!(
                w.contains(&format!("reaches {at} mm of its 20.5 mm and"))
                    && w.contains(&format!("(a move below {below} mm and")),
                "{w}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
