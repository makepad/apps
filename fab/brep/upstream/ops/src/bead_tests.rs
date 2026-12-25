
    use super::*;
    use solidcore::blend::fillet_executive::NoRoomReason;
    use solidcore::error::blend::BlendFailure;
    use solidcore::error::{Bound, Failure, Fit};
    use solidcore::primitive::api_primitives::create_box;
    use solidcore::Point3;

    /// A fit of 0 (the kernel's "no size builds") is no room, not a size to retry with: a
    /// face narrower than its own tolerance is not a part a test can build, so the refusal is
    /// made as the kernel makes it.
    #[test]
    fn a_fit_of_zero_is_no_room() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        for (reason, measure) in [
            (NoRoomReason::LegPastFace, FitMeasure::Leg),
            (NoRoomReason::BeadCutsFace, FitMeasure::Sagitta),
        ] {
            for size in [0.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                let e = Failure::new("test", BlendFailure::NoRoom(reason))
                    .with_fit(Fit::closed(size, measure, Bound::AtMost, None))
                    .into_error();
                assert!(
                    matches!(refused(&k, &b, e), Ok(Error::NoRoom)),
                    "{measure:?} {size}"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
