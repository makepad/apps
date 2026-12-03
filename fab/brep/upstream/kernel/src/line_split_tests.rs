
    use super::*;

    #[test]
    fn points_on_the_segment_are_cut_once_and_the_ends_and_off_line_points_are_not() {
        let (a, b) = ([0.0, 0.0], [10.0, 0.0]);
        let pts = [
            [0.0, 0.0],
            [10.0, 0.0],
            [4.0, 0.0],
            [4.0, 0.0],
            [7.0, 0.5],
            [12.0, 0.0],
        ];
        assert_eq!(points_along_segment(a, b, &pts, 1e-6), vec![0.4]);
        assert!(points_along_segment(a, a, &pts, 1e-6).is_empty());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
