
    use super::RayFrame;

    #[test]
    fn a_ray_down_z_hits_the_triangle_under_it_at_its_height_and_misses_beside_it() {
        let frame = RayFrame::new([0.2, 0.2, 5.0], [0.0, 0.0, -1.0]).unwrap();
        let triangle = [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]];
        assert_eq!(frame.hit(triangle), Some(4.0));
        let beside = triangle.map(|[x, y, z]| [x + 2.0, y, z]);
        assert_eq!(frame.hit(beside), None);
        assert_eq!(
            frame.nearest([None, Some(beside), Some(triangle)].into_iter()),
            Some((4.0, 2))
        );
    }

    #[test]
    fn a_zero_or_non_finite_direction_has_no_frame() {
        assert!(RayFrame::new([0.0; 3], [0.0; 3]).is_none());
        assert!(RayFrame::new([0.0; 3], [f64::NAN, 0.0, 0.0]).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
