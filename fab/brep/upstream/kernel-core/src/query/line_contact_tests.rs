
    use super::*;
    use crate::kernel::CancelToken;
    use crate::primitive::api_primitives::create_cylinder;
    use crate::topology::brep::p3::brep_copy;

    #[test]
    fn cancelled_or_out_of_fuel_query_propagates_error_instead_of_false() {
        let mut setup = Kernel::default();
        let base_a = create_cylinder(&mut setup, Point3::new(0.0, 0.0, 0.0), 5.0, 20.0).unwrap();
        let base_b = create_cylinder(&mut setup, Point3::new(10.0, 0.0, 0.0), 5.0, 20.0).unwrap();

        // Sanity check: uncancelled query succeeds with true.
        let mut a = brep_copy(&mut setup, &base_a).unwrap();
        let mut b = brep_copy(&mut setup, &base_b).unwrap();
        assert!(bodies_touch_along_line(&mut setup, &mut a, &mut b, 1e-5).unwrap());

        // Every poll budget before completion (covering entry, brep_bounding_box, collect_faces,
        // face_bounding_box, and the generator walker) must return Cancelled, never Ok(false).
        let mut saw_cancelled = false;
        for polls in 0..=40 {
            let mut k = Kernel::default();
            let mut a = brep_copy(&mut k, &base_a).unwrap();
            let mut b = brep_copy(&mut k, &base_b).unwrap();
            k.cancel = Some(CancelToken::after_polls(polls));
            match bodies_touch_along_line(&mut k, &mut a, &mut b, 1e-5) {
                Err(SolidError::Cancelled { .. }) => saw_cancelled = true,
                Ok(true) => break,
                other => panic!("polls={polls}: expected Cancelled or Ok(true), got {other:?}"),
            }
        }
        assert!(
            saw_cancelled,
            "must have exercised cancellation at least once"
        );

        // Same guarantee for OutOfFuel across every fuel budget before completion.
        let mut saw_out_of_fuel = false;
        for fuel in 0..=40 {
            let mut k = Kernel::default();
            let mut a = brep_copy(&mut k, &base_a).unwrap();
            let mut b = brep_copy(&mut k, &base_b).unwrap();
            k.cancel = Some(CancelToken::with_fuel(fuel));
            match bodies_touch_along_line(&mut k, &mut a, &mut b, 1e-5) {
                Err(SolidError::OutOfFuel { .. }) => saw_out_of_fuel = true,
                Ok(true) => break,
                other => panic!("fuel={fuel}: expected OutOfFuel or Ok(true), got {other:?}"),
            }
        }
        assert!(
            saw_out_of_fuel,
            "must have exercised out-of-fuel at least once"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
