
    use super::*;

    #[test]
    fn a_slanted_cylinder_bounds_radial_change_along_the_screw_axis() {
        let placement = Axis2Placement::new(Vec3::ZERO, Vec3::X, Vec3::new(0.0, 0.8, 0.6));
        let band = slab_cylinder_band(
            &placement,
            Vec3::ZERO,
            Vec3::Z,
            Ivl::new(-1.0, 1.0),
            Ivl::new(2.0, 2.2),
        )
        .unwrap();

        // On the +Y ray its circle coordinate is 0.8 r + 0.6 h.
        // Over this slab, both extreme radii and both rates must be enclosed.
        assert!(band.radius.lo <= (2.0 - 0.6) / 0.8);
        assert!(band.radius.hi >= (2.2 + 0.6) / 0.8);
        assert!(band.radius_by_cylinder_radius.lo <= 1.0 / 0.8);
        assert!(band.radius_by_cylinder_radius.hi >= 1.0 / 0.8);
        assert!(band.radius_by_height >= 0.6 / 0.8);
        assert!(band.radius_by_angle > 0.0);
    }

    #[test]
    fn a_cylinder_crossed_by_the_ray_origins_refuses_the_slab() {
        let placement = Axis2Placement::new(Vec3::ZERO, Vec3::X, Vec3::new(0.0, 0.8, 0.6));
        assert!(slab_cylinder_band(
            &placement,
            Vec3::ZERO,
            Vec3::Z,
            Ivl::new(-5.0, 5.0),
            Ivl::from(2.0),
        )
        .is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
