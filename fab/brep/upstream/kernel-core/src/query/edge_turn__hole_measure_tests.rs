
    use super::*;

    #[test]
    fn angles_between_directions_are_exact_for_tiny_leans() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        assert!(angle_between_deg(z, Vec3::new(0.0, 0.0, 3.0)).abs() < 1e-12);
        assert!((angle_between_deg(z, Vec3::new(1.0, 0.0, 0.0)) - 90.0).abs() < 1e-12);
        assert!((angle_between_deg(z, Vec3::new(0.0, 0.0, -2.0)) - 180.0).abs() < 1e-12);
        let tiny = 1e-6;
        let got = angle_between_deg(z, Vec3::new(tiny, 0.0, 1.0));
        assert!((got - tiny * 180.0 / PI).abs() < 1e-12, "{got}");
    }

    #[test]
    fn a_point_lies_its_distance_square_to_a_line_and_a_cone_widens_by_its_tangent() {
        let d = distance_to_line(
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(4.0, 5.0, 9.0),
        );
        assert!((d - 5.0).abs() < 1e-12);
        assert!((cone_radius(5.0, PI / 4.0) - 5.0).abs() < 1e-12);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
