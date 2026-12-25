
    use super::*;
    use crate::surface::procedural_sweep::ScrewMotion;

    #[test]
    fn cylinder_motion_refuses_non_finite_bounds_before_the_zero_height_shortcut() {
        let root = || Inverse {
            source: Ivl::from(0.5),
            height: Ivl::from(0.0),
            height_rate: Ivl::from(0.5),
            height_by_radius: Ivl::from(0.5),
        };
        let rate = Ivl::new(-0.25, 0.5);
        let angle = 0.125;
        let rise = Ivl::from(0.75);
        let (unchanged, returned_rate, returned_angle) =
            root().follow_cylinder(rate, angle, 0.0, rise).unwrap();
        assert_eq!(unchanged.height_rate, Ivl::from(0.5));
        assert_eq!(returned_rate, rate);
        assert_eq!(returned_angle, angle);

        for value in [f64::NEG_INFINITY, f64::INFINITY, f64::NAN] {
            let unbounded = Ivl::from(value);
            for result in [
                root().follow_cylinder(unbounded, angle, 0.0, rise),
                root().follow_cylinder(rate, value, 0.0, rise),
                root().follow_cylinder(rate, angle, value, rise),
                root().follow_cylinder(rate, angle, 0.0, unbounded),
            ] {
                assert!(matches!(
                    result,
                    Err(SolidError::InvalidInput { operation: OP, .. })
                ));
            }
        }
    }

    #[test]
    fn a_translating_perpendicular_cap_adds_its_axial_travel() {
        use crate::geom::axis2_placement::Axis2Placement;

        let cap = Axis2Placement::new(Vec3::new(0.0, 0.0, 15.0), Vec3::X, Vec3::Y);
        let moved = Axis2Placement::new(Vec3::new(0.0, 0.0, 14.75), Vec3::X, Vec3::Y);
        let tilted = Axis2Placement::new(Vec3::new(0.0, 0.0, 14.75), Vec3::X, Vec3::Z);
        let root = Inverse {
            source: Ivl::from(0.5),
            height: Ivl::from(0.0),
            height_rate: Ivl::from(0.5),
            height_by_radius: Ivl::from(0.5),
        };
        let bound = |new| {
            cap_axial_motion(
                [&cap, new],
                Vec3::Z,
                Ivl::from(0.5),
                Ivl::from(9.0),
                &root,
                Ivl::from(-0.25),
                0.0,
            )
        };

        // A plane perpendicular to the screw axis fixes the endpoint's height.
        // Its motion is exactly the plane's own axial travel.
        assert!(bound(&cap).unwrap() <= 1e-12);
        assert!((0.25..=0.25 + 1e-12).contains(&bound(&moved).unwrap()));
        assert!(bound(&tilted).is_err());
    }

    #[test]
    fn a_tilted_cap_disk_keeps_its_transverse_projection() {
        use crate::geom::axis2_placement::Axis2Placement;

        let [u, v] = cap_disk_parameters(
            &Axis2Placement::IDENTITY,
            [1.0; 2],
            Vec3::ZERO,
            Vec3::new(0.0, 0.6, 0.8),
            2.0,
            Ivl::from(0.0),
        )
        .unwrap();
        assert!(u.lo <= -2.0 && u.hi >= 2.0);
        assert!(v.lo <= -1.6 && v.hi >= 1.6);
    }

    #[test]
    fn a_parallel_land_bounds_the_actual_radius_and_azimuthal_rate() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::kernel::Kernel;
        use crate::surface::cone::Cone;

        let k = Kernel::default();
        let cylinder = |centre, radius| {
            let frame = Axis2Placement::new(centre, Vec3::X, Vec3::Y);
            Cone::create_canonical_cylinder(&k, &frame, radius).unwrap()
        };
        let coaxial = cylinder(Vec3::new(0.0, 0.0, 40.0), 5.0);
        let radius = coaxial_cylinder_radius(&coaxial, Vec3::ZERO, Vec3::Z)
            .unwrap()
            .unwrap();
        assert!(radius.lo <= 5.0 && radius.hi >= 5.0);

        let shifted = cylinder(Vec3::new(0.001, 0.0, 40.0), 5.0);
        assert!(coaxial_cylinder_radius(&shifted, Vec3::ZERO, Vec3::Z)
            .unwrap()
            .is_none());
        let band = parallel_cylinder_band(&shifted, Vec3::ZERO, Vec3::Z, 0.002)
            .unwrap()
            .unwrap();
        assert!(band.radius.lo <= 4.999 && band.radius.hi >= 5.001);
        assert!(band.radius_by_angle >= 0.001);

        let moved = cylinder(Vec3::new(0.001, 0.0, 40.0), 4.8);
        let after = parallel_cylinder_band(&moved, Vec3::ZERO, Vec3::Z, 0.002)
            .unwrap()
            .unwrap();
        let gain = band.radius_by_circle.hull(after.radius_by_circle);
        let radial_motion = (after.circle_radius - band.circle_radius) * gain;
        let e = Ivl::from(0.001);
        // Along the ray perpendicular to the centre shift, the crossing is
        // sqrt(R²-e²). Along the parallel ray it moves exactly by the radius change.
        let perpendicular = |radius: Ivl| (radius * radius - e * e).sqrt();
        let normal_motion = perpendicular(Ivl::from(4.8)) - perpendicular(Ivl::from(5.0));
        assert!(radial_motion.lo <= normal_motion.lo && radial_motion.hi >= normal_motion.hi);
        assert!(radial_motion.lo <= -0.2 && radial_motion.hi >= -0.2);

        let touching_axis = cylinder(Vec3::new(5.0, 0.0, 0.0), 5.0);
        assert!(
            parallel_cylinder_band(&touching_axis, Vec3::ZERO, Vec3::Z, 6.0)
                .unwrap()
                .is_none()
        );
    }

    fn band() -> Band {
        let motion = ScrewMotion::new(Vec3::ZERO, Vec3::Z, 1.5, None).unwrap();
        let flanks = [-1.0, 1.0].map(|sign| Flank {
            section: ScrewOffsetSection::new(
                Vec3::new(4.0, 0.0, sign * 0.2),
                Vec3::new(5.2, 0.0, sign * 0.62),
                &motion,
                0.0,
            )
            .unwrap(),
            radius: Affine {
                origin: Ivl::from(4.0),
                rate: Ivl::from(1.2),
            },
            distance: Affine {
                origin: Ivl::from(0.0),
                rate: Ivl::from(0.02),
            },
            radial: Vec3::X,
            cancel: None,
        });
        Band {
            flanks,
            radii: [4.1, 5.0].map(|r| Affine {
                origin: Ivl::from(r),
                rate: Ivl::from(0.0),
            }),
            pitch: 1.5,
            winding: 0,
            cancel: None,
        }
    }

    #[test]
    fn a_finite_thread_move_certifies_both_lands_throughout_the_move() {
        let band = band();
        assert!(band.first_event(1.0).unwrap().is_none());
        let roots = band.certify().unwrap();
        assert!(roots
            .into_iter()
            .flatten()
            .all(|x| 0.0 < x.lo && x.hi < 1.0));
        let [left, right] = band.surviving_section(1.0).unwrap();
        assert!(matches!(left, SectionBoundary::Cylinder { index: 0, .. }));
        assert!(matches!(right, SectionBoundary::Cylinder { index: 1, .. }));
    }

    #[test]
    fn cancellation_stops_section_certification() {
        let mut band = band();
        let token = CancelToken::new();
        token.cancel();
        band.cancel = Some(token);
        assert!(band
            .first_event(1.0)
            .is_err_and(|error| error.is_unported_or_cancelled()));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
