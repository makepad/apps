
    use super::*;

    const X: (f64, f64) = (1e-6, 1e-9);

    #[test]
    fn stretches_of_one_line_overlap_whatever_the_direction_sign() {
        let a = (
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            (-10.0, 0.0),
        );
        // Reversed axis from z = 5: its 2..12 is z in -7..3.
        let b = (
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(0.0, 0.0, -1.0),
            (2.0, 12.0),
        );
        assert!((coaxial_overlap(a, b, X.0, X.1) - 7.0).abs() < 1e-9);
        assert!((coaxial_overlap(b, a, X.0, X.1) - 7.0).abs() < 1e-9);
    }

    #[test]
    fn apart_off_axis_or_tilted_is_nothing() {
        let a = (
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            (-10.0, 0.0),
        );
        let apart = (
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(0.0, 0.0, -1.0),
            (2.0, 4.0),
        );
        let off = (
            Vec3::new(1.0, 0.0, 5.0),
            Vec3::new(0.0, 0.0, -1.0),
            (2.0, 12.0),
        );
        let tilted = (
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(0.01, 0.0, -1.0),
            (2.0, 12.0),
        );
        let none = (
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(0.0, 0.0, 0.0),
            (2.0, 12.0),
        );
        for b in [apart, off, tilted, none] {
            assert_eq!(coaxial_overlap(a, b, X.0, X.1), 0.0);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
