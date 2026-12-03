
    use super::*;
    use crate::{make_cone, make_cylinder};
    use solidcore_record::{Plane, Vec3};

    /// A round face's free end in the plane z = `z`, the face running on along +Z for `room`.
    fn seat_at(z: f64, radius: f64, room: f64) -> SeatFrame {
        SeatFrame {
            plane: Plane {
                origin: Vec3::new(0.0, 0.0, z),
                x: Vec3::X,
                y: Vec3::Y,
            },
            inward: 1.0,
            room,
            at: Vec3::new(radius, 0.0, z + room / 2.0),
        }
    }

    fn union(a: Body, b: Body) -> Body {
        boolean(a, b, BooleanOp::Union).unwrap().unwrap()
    }

    fn cut(a: Body, b: Body) -> Body {
        boolean(a, b, BooleanOp::Subtract).unwrap().unwrap()
    }

    /// A shaft of radius 10 from z = 0 to z = 30.
    fn shaft() -> Body {
        make_cylinder([0.0; 3], 10.0, 30.0).unwrap()
    }

    #[test]
    fn a_plain_shaft_ends_free_and_is_a_whole_band() {
        let body = shaft();
        let seat = seat_at(0.0, 10.0, 30.0);
        let e = extent_in(&body, &seat).unwrap();
        assert!(e.low.abs() < 1e-5 && (e.high - 30.0).abs() < 1e-5, "{e:?}");
        assert!((e.across - 10.0).abs() < 1e-5, "{e:?}");
        let end = past_end(&body, &seat, 10.0, false, 9.0);
        assert!(end.free && end.open && end.out, "{end:?}");
        let far = far_end(&seat);
        assert!((far.plane.origin.z - 30.0).abs() < 1e-12 && far.inward < 0.0);
        let end = past_end(&body, &far, 10.0, false, 9.0);
        assert!(end.free && end.open && end.out, "{end:?}");
        assert_eq!(whole_band(&body, &seat, 10.0), Ok(true));
        // Nothing stands over the shaft past its far end.
        assert_eq!(stands_over(&body, &seat, 10.0, 10.0, 30.0, 35.0), Ok(10.0));
        // A face the body does not have: no band to read.
        assert_eq!(whole_band(&body, &seat, 4.0), Err(RoundFaceRefusal::NoBand));
    }

    #[test]
    fn a_chamfered_end_is_read_as_a_cone() {
        // The end chamfered 1 mm by 1 mm: a cone from radius 9 at z = -1 up to 10 at z = 0.
        let body = union(
            shaft(),
            make_cone([0.0, 0.0, -1.0], 9.0, 10.0, 1.0).unwrap(),
        );
        let seat = seat_at(0.0, 10.0, 30.0);
        let end = past_end(&body, &seat, 10.0, false, 9.5);
        assert!(end.open && end.out && !end.step && end.cone, "{end:?}");
        assert!(
            (end.end - 1.0).abs() < 1e-5 && (end.rim - 9.0).abs() < 1e-3,
            "{end:?}"
        );
        assert!((end.through - 0.5).abs() < 1e-3, "{end:?}");
        assert!((end_run_out(&end) - 1.0).abs() < 1e-5);
        assert!((end_run_past(&end, 0.1) - 1.1).abs() < 1e-5);
        // The shaft grown to radius 12: the 45 degree cone meets the new surface 2 mm further
        // in (the rim is read to a thousandth, so the slope is known to as much).
        assert!((end_carried(&end, 10.0, 12.0) - 2.0).abs() < 1e-2);
        // A shut end has no chamfer to carry.
        assert!(end_carried(&shut_end(10.0), 10.0, 12.0).abs() < 1e-12);
    }

    #[test]
    fn a_neck_is_a_step_and_a_collar_shuts_the_end() {
        let seat = seat_at(0.0, 10.0, 30.0);
        let necked = union(
            shaft(),
            make_cylinder([0.0, 0.0, -20.0], 6.0, 20.0).unwrap(),
        );
        let end = past_end(&necked, &seat, 10.0, false, 9.0);
        assert!(
            end.open && end.step && (end.neck - 6.0).abs() < 1e-5,
            "{end:?}"
        );
        assert!(end.out && end.through.abs() < 1e-9, "{end:?}");
        assert!(end_run_past(&end, 0.1).abs() < 1e-12);
        let collared = union(shaft(), make_cylinder([0.0, 0.0, -5.0], 15.0, 5.0).unwrap());
        let end = past_end(&collared, &seat, 10.0, false, 9.0);
        assert!(!end.open && !end.out, "{end:?}");
        // The collar stands 15 mm from the axis over the 5 mm past the end.
        let over = stands_over(&collared, &seat, 10.0, 10.0, -5.0, 0.0).unwrap();
        assert!((over - 15.0).abs() < 1e-5, "{over}");
        // The block a face grown by 2 mm on its own stretch is cut out with.
        let block = grow_block(&collared, &seat, 10.0, 2.0, 0.0, 0.5).unwrap();
        assert!(
            (block.radius - (15.0 + 10.0 + 2.0 + 1.0)).abs() < 1e-5,
            "{block:?}"
        );
        assert!(
            block.from.abs() < 1e-12 && (block.to - 30.5).abs() < 1e-12,
            "{block:?}"
        );
    }

    #[test]
    fn a_counterbore_past_a_bore_is_a_step_with_a_clear_ledge() {
        // A hub of radius 20 from z = -4 to 30, a bore of radius 5 through it and a counterbore
        // of radius 8 from its end at z = -4 to z = 0.
        let hub = make_cylinder([0.0, 0.0, -4.0], 20.0, 34.0).unwrap();
        let hub = cut(hub, make_cylinder([0.0, 0.0, -10.0], 5.0, 50.0).unwrap());
        let hub = cut(hub, make_cylinder([0.0, 0.0, -10.0], 8.0, 10.0).unwrap());
        let seat = seat_at(0.0, 5.0, 30.0);
        let end = past_end(&hub, &seat, 5.0, true, 5.5);
        assert!(end.open && end.out && end.step && !end.cone, "{end:?}");
        assert_eq!(beside_clear(&hub, &seat, 5.0, 6.0), Ok(true));
        assert_eq!(beside_clear(&hub, &seat, 5.0, 9.0), Ok(false));
        assert_eq!(whole_band(&hub, &seat, 5.0), Ok(true));
    }

    #[test]
    fn hostile_numbers_are_refused_or_shut_never_a_panic() {
        let body = shaft();
        let seat = seat_at(0.0, 10.0, 30.0);
        let no_frame = SeatFrame {
            plane: Plane {
                origin: Vec3::ZERO,
                x: Vec3::X,
                y: Vec3::X,
            },
            ..seat
        };
        assert_eq!(extent_in(&body, &no_frame), Err(RoundFaceRefusal::Seat));
        assert!(!past_end(&body, &no_frame, 10.0, false, 9.0).open);
        for bad in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
            let _ = past_end(&body, &seat, bad, false, bad);
            let _ = past_end(&body, &seat, 10.0, true, bad);
            assert!(
                stands_over(&body, &seat, bad, 10.0, 0.0, 5.0).is_err(),
                "{bad}"
            );
            assert!(beside_clear(&body, &seat, 10.0, bad).is_err(), "{bad}");
            assert!(whole_band(&body, &seat, bad).is_err(), "{bad}");
            assert!(
                grow_block(&body, &seat, bad, 1.0, 0.0, 0.0).is_err(),
                "{bad}"
            );
        }
        assert!(grow_block(&body, &seat, 10.0, f64::NAN, 0.0, 0.0).is_err());
        assert!(stands_over(&body, &seat, 10.0, f64::NAN, 0.0, 5.0).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
