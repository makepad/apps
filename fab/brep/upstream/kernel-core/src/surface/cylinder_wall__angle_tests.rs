
    use super::*;

    #[test]
    fn the_angle_about_an_axis_runs_from_radial_towards_tangent() {
        let (z, x, y, o) = ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3]);
        assert!(
            (angle_about([0.0, 2.0, 5.0], o, z, x, y) - std::f64::consts::FRAC_PI_2).abs() < 1e-12
        );
        assert!((angle_about([-3.0, 0.0, -1.0], o, z, x, y) - std::f64::consts::PI).abs() < 1e-12);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
