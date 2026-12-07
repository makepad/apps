
    use super::*;

    fn l(v: [Option<f64>; 6]) -> Limits {
        let [major_max, major_min, pitch_max, pitch_min, minor_max, minor_min] = v;
        Limits {
            major_max,
            major_min,
            pitch_max,
            pitch_min,
            minor_max,
            minor_min,
        }
    }

    /// The thread failure a result fails with; `None` for a result that is `Ok`.
    fn failure<T>(r: crate::Result<T>) -> Option<ThreadFailure> {
        r.err().and_then(|e| e.thread_failure().copied())
    }

    /// Each clause of the rule refuses on its own, and the limits the families leave out take no part.
    #[test]
    fn the_rule_of_a_thread() {
        let thread = l([
            Some(0.25),
            Some(0.2408),
            Some(0.2164),
            Some(0.2127),
            Some(0.1876),
            None,
        ]);
        assert_eq!(thread.checked_as_thread(), Ok(thread));
        let nut = l([
            None,
            Some(0.25),
            Some(0.2224),
            Some(0.2175),
            Some(0.207),
            Some(0.196),
        ]);
        assert_eq!(nut.checked_as_thread(), Ok(nut));
        let pitch_only = l([None, None, Some(0.2803), Some(0.2768), None, None]);
        assert_eq!(pitch_only.checked_as_thread(), Ok(pitch_only));
        let no_pitch = l([Some(0.5), None, None, None, Some(0.4), None]);
        assert_eq!(no_pitch.checked_as_thread(), Ok(no_pitch));
        let invalid = |x: Limits| {
            matches!(
                failure(x.checked_as_thread()),
                Some(ThreadFailure::Invalid { .. })
            )
        };
        assert!(invalid(Limits::default()));
        for bad in [0.0, -0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(
                invalid(Limits {
                    minor_max: Some(bad),
                    ..thread
                }),
                "{bad}"
            );
        }
        assert!(invalid(Limits {
            pitch_min: Some(0.2165),
            ..thread
        })); // a pitch zone below zero width
        assert!(invalid(Limits {
            minor_max: Some(0.2127),
            ..thread
        })); // the minor reaches the pitch diameter
        assert!(invalid(Limits {
            pitch_max: Some(0.2408),
            ..thread
        })); // the pitch reaches the major diameter
        assert!(invalid(Limits {
            minor_max: Some(0.5),
            ..no_pitch
        })); // with no pitch limit, minor against major
             // A zone of zero width is a thread (no largest limit below its smallest).
        let zero = Limits {
            pitch_min: Some(0.2164),
            ..thread
        };
        assert_eq!(zero.checked_as_thread(), Ok(zero));
    }

    #[test]
    fn positive() {
        assert_eq!(checked_positive("t", 0.1), Ok(0.1));
        for bad in [0.0, -0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                failure(checked_positive("t", bad)),
                Some(ThreadFailure::Invalid { why: "t" })
            );
        }
    }

    #[test]
    fn basic_diameters_must_be_strictly_in_order_and_above_zero() {
        assert_eq!(
            checked_basic_in_order([0.8, 0.9], 0.95, 1.0, Some(1.01)),
            Ok(())
        );
        assert_eq!(checked_basic_in_order([0.8, 0.9], 0.95, 1.0, None), Ok(()));
        for (minors, pd, major, internal) in [
            ([1.0, 1.0], 1.0, 1.0, None),
            ([0.8, 0.95], 0.95, 1.0, None),
            ([0.8, 0.9], 1.0, 1.0, None),
            ([0.8, 0.9], 0.95, 1.0, Some(1.0)),
            ([0.0, 0.9], 0.95, 1.0, None),
            ([-0.1, 0.9], 0.95, 1.0, None),
            ([f64::NAN, 0.9], 0.95, 1.0, None),
            ([0.8, 0.9], 0.95, f64::INFINITY, None),
            ([0.8, 0.9], 0.95, 1.0, Some(f64::NAN)),
        ] {
            assert!(
                matches!(
                    failure(checked_basic_in_order(minors, pd, major, internal)),
                    Some(ThreadFailure::Invalid { .. })
                ),
                "{minors:?} {pd} {major} {internal:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
