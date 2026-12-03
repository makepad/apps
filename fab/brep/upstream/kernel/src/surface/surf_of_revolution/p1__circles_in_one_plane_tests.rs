
    use super::*;

    /// Coincident centres, radii 100 and 1, tilt 1e-7, tol 1e-6: the small circle stays within
    /// tol (1e-7) of the large one's plane, the large one reaches 1e-5 from the small one's.
    #[test]
    fn the_larger_circles_extent_also_counts() {
        let o = Point3::ZERO;
        assert!(!circles_in_one_plane(
            (o, Vec3::Z, 100.0),
            (o, Vec3::Z, 1.0),
            1e-7,
            1e-6
        ));
        assert!(circles_in_one_plane(
            (o, Vec3::Z, 1.0),
            (o, Vec3::Z, 1.0),
            1e-7,
            1e-6
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
