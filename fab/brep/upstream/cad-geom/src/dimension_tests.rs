
    use super::*;

    #[test]
    fn outward_drops_the_normal() {
        let out = outward([0.0; 3], [3.0, 0.0, 9.0], [0.0, 0.0, 1.0]);
        assert_eq!(out, Some([1.0, 0.0, 0.0]));
        assert_eq!(
            outward([0.0; 3], [0.0, 0.0, 5.0], [0.0, 0.0, 1.0]),
            None,
            "straight up: no way across"
        );
    }

    #[test]
    fn a_short_handle_still_reaches_its_least_length() {
        assert_eq!(
            handle_end([0.0, 0.0], [0.0, 40.0], [0.0, 1.0], 30.0),
            [0.0, 40.0]
        );
        assert_eq!(
            handle_end([0.0, 0.0], [0.0, 10.0], [0.0, 1.0], 30.0),
            [0.0, 30.0]
        );
        assert_eq!(behind([0.0, 30.0], [0.0, 1.0], 9.0), [0.0, 21.0]);
    }

    #[test]
    fn the_nearest_grip_within_reach_is_taken() {
        let grips = [[0.0, 0.0], [10.0, 0.0], [4.0, 0.0]];
        assert_eq!(nearest_within(grips, [5.0, 0.0], 3.0), Some(2));
        assert_eq!(nearest_within(grips, [50.0, 0.0], 3.0), None);
        assert_eq!(screen_unit([3.0, 4.0]), Some([0.6, 0.8]));
        assert_eq!(screen_unit([0.0, 0.0]), None);
        assert!((screen_distance([0.0, 0.0], [3.0, 4.0]) - 5.0).abs() < 1e-12);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
