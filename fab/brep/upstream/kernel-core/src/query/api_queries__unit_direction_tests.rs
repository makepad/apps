
    use super::*;

    /// A direction of any length is made unit; one of no length or not finite is refused. The
    /// match tolerance is ten times the larger of the body's tolerance and 1e-9 of its size.
    #[test]
    fn unit_directions_and_the_match_tolerance() {
        for v in [Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 2.0)] {
            let unit = unit_direction(v).unwrap();
            assert!((unit - Vec3::Z).length_squared() < 1e-30, "{unit:?}");
        }
        assert!(unit_direction(Vec3::ZERO).is_err());
        assert!(unit_direction(Vec3::new(f64::NAN, 0.0, 1.0)).is_err());
        assert!(unit_direction(Vec3::new(f64::INFINITY, 0.0, 1.0)).is_err());
        assert!(!is_unit_direction(Vec3::new(0.0, 0.0, 2.0)));
        assert!((vertex_match_tolerance(1e-6, 10.0) - 1e-5).abs() < 1e-18);
        assert!((vertex_match_tolerance(0.0, 1e3) - 1e-5).abs() < 1e-18);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
