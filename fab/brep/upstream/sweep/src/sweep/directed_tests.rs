
    use super::*;

    fn refused_here(r: &Result<impl Sized>) -> bool {
        matches!(r, Err(SolidError::InvalidInput { operation, .. }) if *operation == OP)
    }

    /// A segment of length 5 (3-4-0) is made with ends where given; ends 1e-10 apart, the
    /// same point and a NaN are refused for `apart` 1e-9.
    #[test]
    fn a_segment_needs_its_ends_proved_apart() {
        let a = Point3::new(1.0, 2.0, 3.0);
        let b = Point3::new(4.0, 6.0, 3.0);
        let l = segment_apart(a, b, 1e-9).unwrap();
        assert_eq!(l.line_point(), a);
        assert!(refused_here(&segment_apart(
            a,
            Point3::new(1.0 + 1e-10, 2.0, 3.0),
            1e-9
        )));
        assert!(refused_here(&segment_apart(a, a, 1e-9)));
        assert!(refused_here(&segment_apart(
            a,
            Point3::new(f64::NAN, 0.0, 0.0),
            1e-9
        )));
    }

    /// A direction of length 5 is made unit; zero, too short and NaN directions are
    /// refused with this module's operation, before any kernel call.
    #[test]
    fn a_direction_is_made_unit_or_refused() {
        let d = direction(Vec3::new(3.0, 4.0, 0.0), "x").unwrap();
        assert!(
            (d - Vec3::new(0.6, 0.8, 0.0)).length() <= 4.0 * f64::EPSILON,
            "{d:?}"
        );
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1e-13, 0.0, 0.0),
            Vec3::new(f64::NAN, 1.0, 0.0),
        ] {
            assert!(refused_here(&direction(v, "x")), "{v:?}");
        }
        let mut k = Kernel::default();
        let mut b = Brep::new_with_infinite_region().unwrap();
        assert!(refused_here(&revolve(
            &mut k,
            &[],
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            90.0,
            false
        )));
        assert!(refused_here(&section_square_to(
            &k,
            &mut b,
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(f64::INFINITY, 0.0, 0.0),
            &PlanarSectionOptions::default()
        )));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
