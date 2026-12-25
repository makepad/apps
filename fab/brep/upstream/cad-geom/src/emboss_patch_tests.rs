
    use super::{patch_outline, picked_pieces};

    #[test]
    fn under_each_box_the_piece_nearest_the_pick_is_kept() {
        let (o, x, y) = ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let boxes = [
            [[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]],
            [[8.0, -2.0], [12.0, -2.0], [12.0, 2.0], [8.0, 2.0]],
        ];
        let inside = [
            [0.0, 0.0, 5.0],
            [0.0, 0.0, -5.0],
            [10.0, 0.0, -5.0],
            [30.0, 0.0, 5.0],
            [1.0, 1.0, 5.0],
        ];
        let group = [0, 1, 2, 3, 0];
        let frame = [o, x, y];
        let above = [4.0, 14.0, 14.0, 4.0, 4.0];
        let below = [14.0, 4.0, 4.0, 14.0, 14.0];
        assert_eq!(
            picked_pieces(frame, &boxes, &inside, &group, &above, 1e-6),
            Some(vec![0, 2, 4])
        );
        assert_eq!(
            picked_pieces(frame, &boxes, &inside, &group, &below, 1e-6),
            Some(vec![1, 2])
        );
        let level = [4.0, 4.0, 4.0, 4.0, 4.0];
        assert_eq!(
            picked_pieces(frame, &boxes, &inside, &group, &level, 1e-6),
            None
        );
    }

    #[test]
    fn overlapping_boxes_keep_one_side_together() {
        let frame = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let boxes = [
            [[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]],
            [[1.0, -2.0], [5.0, -2.0], [5.0, 2.0], [1.0, 2.0]],
        ];
        // The near piece's point in one box only, the far piece's in the other only.
        for inside in [
            [[-1.0, 0.0, 5.0], [4.0, 0.0, -5.0]],
            [[4.0, 0.0, 5.0], [-1.0, 0.0, -5.0]],
        ] {
            assert_eq!(
                picked_pieces(frame, &boxes, &inside, &[0, 1], &[4.0, 14.0], 1e-6),
                Some(vec![0])
            );
        }
    }

    #[test]
    fn the_outline_is_the_points_bounds_widened_by_the_reach() {
        let got = patch_outline(&[[-3.0, 8.0], [3.0, 12.0], [0.0, 10.0]], 1.5);
        assert_eq!(
            got,
            Some([[-4.5, 6.5], [4.5, 6.5], [4.5, 13.5], [-4.5, 13.5]])
        );
    }

    #[test]
    fn no_points_or_a_bad_reach_have_no_outline() {
        assert_eq!(patch_outline(&[], 1.0), None);
        assert_eq!(patch_outline(&[[0.0, 0.0]], -1.0), None);
        assert_eq!(patch_outline(&[[0.0, f64::NAN]], 1.0), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
