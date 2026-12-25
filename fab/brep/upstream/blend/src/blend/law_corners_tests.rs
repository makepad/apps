
    use super::*;

    /// #13790: a sphere zone whose two centers coincide is refused with a typed blend
    /// failure that keeps the `SM_ERR` status of the bare `Upstream` it replaced.
    #[test]
    fn a_zone_with_coincident_centers_is_a_typed_failure() {
        let p = Point3::new(1.0, 0.0, 0.0);
        let error = sphere_zone(Point3::ZERO, 1.0, p, p, p, p).unwrap_err();
        assert_eq!(
            error,
            SolidError::blend_trace(OP_ZONE, TraceFailure::ZoneEndsCoincide { distance: 0.0 })
        );
        assert_eq!(error.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// #35660: a foot at either pole of the zone is refused with `ZoneFootAtPole`. A foot
    /// at `one`, the pole of the inversion, has no image: its inversion divided by zero and
    /// the NaN passed every `<=` refusal, failing later as a bad net. A point that is not
    /// finite is refused with `ZonePointNotFinite`, of the invalid-input class, before any
    /// refusal it would slip past.
    #[test]
    fn a_zone_refuses_a_foot_at_either_pole_and_points_not_finite() {
        // the dip corner of `solidcore/tests/wr685_law_corners.rs`, whose zone builds: the
        // ball's centre, its two rail points and the middles of the two touch arcs
        let centre = Point3::new(10.0, 18.0, 18.0);
        let (one, two) = (Point3::new(10.0, 18.0, 20.0), Point3::new(10.0, 20.0, 18.0));
        let first = Point3::new(
            9.836_214_625_857_186,
            19.409_463_435_357_033,
            19.409_463_435_357_033,
        );
        let second = Point3::new(
            10.163_785_374_142_813,
            19.409_463_435_357_033,
            19.409_463_435_357_033,
        );
        let zone = |on_first, on_second| sphere_zone(centre, 2.0, one, two, on_first, on_second);
        assert!(zone(first, second).is_ok());

        let foot_at_pole = SolidError::blend_trace(OP_ZONE, TraceFailure::ZoneFootAtPole);
        for (on_first, on_second) in [(one, second), (first, one), (two, second), (first, two)] {
            assert_eq!(
                zone(on_first, on_second).unwrap_err(),
                foot_at_pole,
                "{on_first:?} {on_second:?}"
            );
        }

        let nan = Point3::new(f64::NAN, 0.0, 0.0);
        let not_finite = SolidError::blend_trace(OP_ZONE, TraceFailure::ZonePointNotFinite);
        assert_eq!(not_finite.kind(), crate::error::ErrorKind::InvalidInput);
        for points in [
            [nan, two, first, second],
            [one, nan, first, second],
            [one, two, nan, second],
            [one, two, first, nan],
            [Point3::new(f64::INFINITY, 0.0, 0.0), two, first, second],
        ] {
            let [one, two, on_first, on_second] = points;
            assert_eq!(
                sphere_zone(centre, 2.0, one, two, on_first, on_second).unwrap_err(),
                not_finite,
                "{points:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
