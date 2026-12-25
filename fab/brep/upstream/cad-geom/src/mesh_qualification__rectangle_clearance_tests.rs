
    use super::*;
    #[test]
    fn rotated_rectangle_plane_separates_overlapping_aabbs() {
        let q = |lo, hi| rectangle_plane_separates_box([0.; 3], [5., 5., 0.], [0., 0., 4.], lo, hi);
        assert!(q([3., -4., -1.], [4., -3., 1.]));
        assert!(q([-4., 3., -1.], [-3., 4., 1.]));
        assert!(!q([0., 0., -1.], [1., 1., 1.]));
        assert!(!q([0., -0.01, -1.], [1., 0.00001, 1.]));
        assert!(!q([0., -0.001, -1.], [1., -0.0001, 1.]));
        assert!(!rectangle_plane_separates_box(
            [0.; 3],
            [1., 1., 1.],
            [2., 2., 2.],
            [3.; 3],
            [4.; 3]
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
