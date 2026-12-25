
    use super::*;

    /// A turn about the line through (5, 0, 0) along Z leaves that line where it was; the same
    /// turn about the origin moves it, and so does a shift along X.
    #[test]
    fn only_a_turn_about_the_line_keeps_it() {
        let (on, dir) = ([5.0, 0.0, 0.0], [0.0, 0.0, 2.0]);
        let about_line = rotation(on, dir, 1.0);
        let about_origin = rotation([0.0; 3], dir, 1.0);
        assert!(about_line.is_ok_and(|m| turned_about_axis(&IDENTITY, &m, on, dir, 50.0, 1e-9)));
        assert!(about_origin.is_ok_and(|m| !turned_about_axis(&IDENTITY, &m, on, dir, 50.0, 1e-6)));
        let shifted = translation([0.01, 0.0, 0.0]);
        assert!(shifted.is_ok_and(|m| !turned_about_axis(&IDENTITY, &m, on, dir, 50.0, 1e-3)));
        assert!(!turned_about_axis(
            &IDENTITY, &IDENTITY, on, [0.0; 3], 50.0, 1e-3
        ));
    }

    /// Both placements may move the body: only how the second differs from the first counts.
    #[test]
    fn a_common_placement_cancels() {
        let (on, dir) = ([0.0, 3.0, 0.0], [1.0, 0.0, 0.0]);
        let place = rotation([1.0, 2.0, 3.0], [0.0, 1.0, 1.0], 0.7);
        let turn = rotation(on, dir, 2.5);
        let (Ok(place), Ok(turn)) = (place, turn) else {
            panic!("rotations")
        };
        let turned = concat(&turn, &place);
        assert!(
            turned_about_axis(&place, &turned, on, dir, 20.0, 1e-9),
            "{turned:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
