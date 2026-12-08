
    use super::*;

    #[test]
    fn triangle_bounds_keep_tiny_crossings_and_reject_parallel_misses() {
        let vertices = [[0.0, 0.0, 1.0], [1e-12, 0.0, 1.0], [0.0, 1e-12, 1.0]];
        assert!(ray_meets_triangle_bounds(
            vertices,
            [1e-13, 1e-13, 0.0],
            [0.0, 0.0, 1.0]
        ));
        assert!(!ray_meets_triangle_bounds(
            vertices,
            [1e-11, 1e-13, 0.0],
            [0.0, 0.0, 1.0]
        ));
        assert!(!ray_meets_triangle_bounds(
            vertices,
            [1e-13, 1e-13, 2.0],
            [0.0, 0.0, 1.0]
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
