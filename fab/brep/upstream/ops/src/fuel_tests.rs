
    use super::*;

    #[test]
    fn defaults_are_sorted_and_positive() {
        assert!(
            DEFAULTS.windows(2).all(|w| w[0].0 < w[1].0),
            "DEFAULTS sorted, no repeats"
        );
        assert!(DEFAULTS.iter().all(|&(_, n)| n > 0));
    }

    #[test]
    fn scopes_set_and_restore() {
        assert_eq!(current(), Fuel::Default);
        within(Fuel::Limit(7), || {
            assert_eq!(limit("any call"), Some(7));
            within(Fuel::Unlimited, || assert_eq!(limit("any call"), None));
            assert_eq!(current(), Fuel::Limit(7));
        });
        assert_eq!(current(), Fuel::Default);
        let r = std::panic::catch_unwind(|| within(Fuel::Limit(1), || panic!("inside")));
        assert!(r.is_err());
        assert_eq!(current(), Fuel::Default);
    }

    #[test]
    fn times_scales_only_a_default() {
        assert_eq!(Fuel::Times(10).limit("no such call"), None);
        assert_eq!(Fuel::Default.limit("no such call"), None);
        // no call has a default yet: the boolean and the planar region boolean run unlimited
        assert_eq!(Fuel::Default.limit("SmApiBoolean"), None);
        assert_eq!(Fuel::Default.limit("planar_regions_boolean"), None);
        if let Some(&(call, n)) = DEFAULTS.first() {
            assert_eq!(Fuel::Times(3).limit(call), Some(n * 3));
        }
    }

    #[test]
    fn counting_scopes_nest_and_restore_on_panic() {
        assert!(!is_counting());
        add_spent(5);
        assert!(!is_counting());

        let (inner, outer_spent) = counting(|| {
            assert!(is_counting());
            add_spent(4);
            let (tag, inner_spent) = counting(|| {
                assert!(is_counting());
                add_spent(7);
                "done"
            });
            assert_eq!(tag, "done");
            assert_eq!(inner_spent, 7);
            add_spent(2);
            inner_spent
        });
        assert_eq!(inner, 7);
        assert_eq!(outer_spent, 13);
        assert!(!is_counting());

        let panicked = std::panic::catch_unwind(|| {
            counting(|| {
                add_spent(9);
                panic!("inside counting");
            })
        });
        assert!(panicked.is_err());
        assert!(!is_counting());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
