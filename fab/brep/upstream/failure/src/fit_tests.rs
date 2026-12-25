
    use super::*;

    /// A closed fit is met at its size and an open one is not; both keep size, measure, bound
    /// and edge as given.
    #[test]
    fn a_fit_keeps_its_bound_and_whether_its_size_builds() {
        for bound in [Bound::AtMost, Bound::AtLeast] {
            let closed = Fit::closed(2.5, FitMeasure::Leg, bound, Some(7_u32));
            let open = Fit::open(2.5, FitMeasure::Leg, bound, Some(7_u32));
            for (fit, inclusive) in [(closed, true), (open, false)] {
                assert_eq!(fit.size, 2.5);
                assert_eq!(fit.measure, FitMeasure::Leg);
                assert_eq!(fit.bound, bound);
                assert_eq!(fit.inclusive, inclusive);
                assert_eq!(fit.edge, Some(7));
            }
            assert_ne!(closed, open);
        }
    }

    /// A fit names a size where it is finite and positive, open or closed: the least positive
    /// float does; 0, a negative size and one not finite do not.
    #[test]
    fn a_fit_names_a_size_only_where_it_is_finite_and_positive() {
        let fit = |size| Fit::closed(size, FitMeasure::Leg, Bound::AtMost, None::<u32>);
        for size in [f64::MIN_POSITIVE, 2.5, f64::MAX] {
            assert!(fit(size).names_a_size(), "{size}");
            let open = Fit::open(size, FitMeasure::Leg, Bound::AtLeast, None::<u32>);
            assert!(open.names_a_size(), "{size}");
        }
        for size in [0.0, -0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!fit(size).names_a_size(), "{size}");
        }
    }

    /// The blend's kinds keep the fork's numbers, and each is the measure of the same name.
    #[test]
    fn a_blend_fit_kind_keeps_the_forks_number_and_its_measure() {
        for (kind, number, measure) in [
            (FitKind::Radius, 0, FitMeasure::Radius),
            (FitKind::Scale, 1, FitMeasure::Scale),
            (FitKind::Chord, 2, FitMeasure::Chord),
        ] {
            assert_eq!(kind as i32, number);
            assert_eq!(FitMeasure::from(kind), measure);
            assert_eq!(
                FitMeasure::from(kind).name(),
                format!("{kind:?}").to_lowercase()
            );
        }
        assert_eq!(FitKind::default(), FitKind::Radius);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
