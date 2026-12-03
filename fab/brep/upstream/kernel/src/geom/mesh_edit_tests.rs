
    use super::*;

    #[test]
    fn plane_snap_distance_is_measured_in_object_space() {
        let mut frame = Transform::IDENTITY;
        assert_eq!(plane_snap_limit(&frame, 0, 0.001), Some(0.001));
        frame.m[0][0] = 0.5;
        assert_eq!(plane_snap_limit(&frame, 0, 0.001), Some(0.0005));
        frame.m[1][0] = 1.0;
        let limit = plane_snap_limit(&frame, 0, 0.001).unwrap();
        assert!((limit - 0.001 * 1.25_f64.sqrt()).abs() < 1e-15);
        assert_eq!(plane_snap_limit(&frame, 3, 0.001), None);
        assert_eq!(plane_snap_limit(&frame, 0, f64::NAN), None);
        assert_eq!(plane_snap_limit(&frame, 0, -1.0), None);
        frame.m[0][0] = 0.0;
        frame.m[1][0] = 0.0;
        assert_eq!(plane_snap_limit(&frame, 0, 0.001), None);
    }

    #[test]
    fn bisect_snaps_both_sides_of_the_plane_and_pins_crossings() {
        assert_eq!(snap_to_plane([-0.001, 2.0, 3.0], 0, 0.001), [0.0, 2.0, 3.0]);
        assert_eq!(snap_to_plane([0.001, 2.0, 3.0], 0, 0.001), [0.0, 2.0, 3.0]);
        assert_eq!(
            snap_to_plane([0.002, 2.0, 3.0], 0, 0.001),
            [0.002, 2.0, 3.0]
        );
        assert_eq!(
            crossing([-1.0, 2.0, 3.0], [3.0, 6.0, 3.0], 0),
            Some([0.0, 3.0, 3.0])
        );
    }

    #[test]
    fn shape_delta_and_weight_preserve_the_reference_offset() {
        let point = Vec3::new(2.0, 4.0, 6.0);
        let shape = Vec3::new(8.0, 2.0, 4.0);
        let reference = Vec3::new(4.0, 2.0, 2.0);
        assert_eq!(
            deform(point, shape, reference, 0.5),
            Some(Vec3::new(4.0, 4.0, 7.0))
        );
        assert_eq!(
            deform(Vec3::ZERO, shape, Vec3::ZERO, 0.5),
            Some(Vec3::new(4.0, 1.0, 2.0))
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
