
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

    #[test]
    fn an_opposed_mate_splits_only_interior_ends_on_its_support() {
        let support = [[0.0, 0.0], [10.0, 0.0]];
        let tolerance = 1e-6;
        let mate = [[10.0, 0.5e-6], [4.0, 0.5e-6]];
        assert_eq!(
            opposed_segment_splits(support, mate, &[], tolerance),
            Some(OpposedSegmentSplits {
                feet: [[10.0, 0.0], [4.0, 0.0]],
                cuts: [None, Some(0.4)],
            })
        );
        assert!(opposed_segment_splits(support, mate, &[0.4], tolerance).is_none());
        assert!(opposed_segment_splits(support, [mate[1], mate[0]], &[], tolerance).is_none());
        assert!(
            opposed_segment_splits(support, [[11.0, 0.0], [4.0, 0.0]], &[], tolerance).is_none()
        );
        assert!(
            opposed_segment_splits(support, [[10.0, 1.5e-6], [4.0, 0.0]], &[], tolerance).is_none()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
