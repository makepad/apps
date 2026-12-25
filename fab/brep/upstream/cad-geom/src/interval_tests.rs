
    use super::*;

    #[test]
    fn rounded_box_length_encloses_a_component_crossing_zero() {
        let vector = [Ivl::new(-4.0, 2.0), Ivl::from(3.0), Ivl::from(0.0)];
        let squared = box3::norm_squared(vector);
        assert!(squared.lo > 8.9 && squared.lo <= 9.0);
        assert!(squared.hi >= 25.0 && squared.hi < 25.1);
        let length = box3::norm(vector);
        assert!(length.lo <= 3.0 && length.hi >= 5.0);
    }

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
