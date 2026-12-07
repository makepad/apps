
    use super::*;

    /// A 10 × 10 square from (0, 0) to (10, 10).
    fn square() -> Vec<Vec<[f64; 2]>> {
        vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]]
    }

    /// A profile far thinner than the margin: x within 1/256 of 0, y within 1.
    fn thin() -> Vec<Vec<[f64; 2]>> {
        let w = 1.0 / 256.0;
        vec![vec![[-w, -1.0], [w, -1.0], [w, 1.0], [-w, 1.0]]]
    }

    const MARGIN: f64 = 1.0 / 64.0;

    #[test]
    fn a_path_through_the_middle_runs_inside() {
        assert!(path_runs_inside(
            &[[-5.0, 5.0], [15.0, 5.0]],
            &[square()],
            MARGIN
        ));
        assert!(path_runs_inside(&[[5.0, 5.0]], &[square()], MARGIN));
    }

    #[test]
    fn a_path_along_the_outline_or_through_a_corner_does_not() {
        assert!(!path_runs_inside(
            &[[0.0, -5.0], [0.0, 15.0]],
            &[square()],
            MARGIN
        ));
        assert!(!path_runs_inside(
            &[[-1.0, 1.0], [1.0, -1.0]],
            &[square()],
            MARGIN
        ));
        assert!(!path_runs_inside(&[[0.0, 5.0]], &[square()], MARGIN));
    }

    #[test]
    fn a_path_just_inside_the_outline_all_round_does_not() {
        // A round wall flush with a round profile: its samples lie inside the profile's chords.
        let e = 1e-6;
        let ring = [
            [e, e],
            [10.0 - e, e],
            [10.0 - e, 10.0 - e],
            [e, 10.0 - e],
            [e, e],
        ];
        assert!(!path_runs_inside(&ring, &[square()], MARGIN));
    }

    #[test]
    fn a_hole_is_not_inside() {
        let mut framed = square();
        framed.push(vec![[2.0, 2.0], [8.0, 2.0], [8.0, 8.0], [2.0, 8.0]]);
        assert!(!path_runs_inside(&[[5.0, 5.0]], &[framed.clone()], MARGIN));
        assert!(path_runs_inside(&[[1.0, 5.0]], &[framed], 0.5));
    }

    #[test]
    fn a_path_across_a_profile_thinner_than_the_margin_runs_inside() {
        assert!(path_runs_inside(
            &[[-1.0, 0.0], [1.0, 0.0]],
            &[thin()],
            MARGIN
        ));
    }

    #[test]
    fn a_crossing_split_by_a_sample_inside_a_thin_profile_still_runs_inside() {
        assert!(path_runs_inside(
            &[[-1.0, 0.0], [0.0, 0.0], [1.0, 0.0]],
            &[thin()],
            MARGIN
        ));
    }

    #[test]
    fn a_crossing_split_by_the_seam_of_a_closed_path_still_runs_inside() {
        // The only crossing of the thin profile is the bottom side, at the seam (0, 0).
        let closed = [
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 5.0],
            [-1.0, 5.0],
            [-1.0, 0.0],
            [0.0, 0.0],
        ];
        assert!(path_runs_inside(&closed, &[thin()], MARGIN));
    }

    #[test]
    fn a_path_that_starts_or_ends_inside_a_thin_profile_does_not_cross_it() {
        assert!(!path_runs_inside(
            &[[0.0, 0.0], [1.0, 0.0]],
            &[thin()],
            MARGIN
        ));
        assert!(!path_runs_inside(
            &[[-1.0, 0.0], [0.0, 0.0]],
            &[thin()],
            MARGIN
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
