
    use super::*;

    fn pe(min: f64, max: f64) -> PeriodicExtent1d {
        PeriodicExtent1d::from_parts(min, max, 1.0, false)
    }

    fn empty(period: f64) -> PeriodicExtent1d {
        PeriodicExtent1d::from_parts(BIG_DOUBLE, -BIG_DOUBLE, period, false)
    }

    #[test]
    fn full_and_predicates() {
        let f = PeriodicExtent1d::full(360.0);
        assert!(f.is_full_period());
        assert_eq!((f.min(), f.max(), f.period()), (0.0, 360.0, 360.0));
        assert!(!f.is_empty());
        assert!(!f.crosses_seam());
        assert!(empty(1.0).is_empty());
        assert!(pe(0.8, 0.2).crosses_seam());
        let mut p = pe(0.2, 0.4);
        p.set_full_period(false);
        assert!(!p.is_full_period());
        p.set_full_period(true);
        assert!(p.is_full_period());
    }

    #[test]
    fn normalize() {
        let e = pe(0.2, 0.4);
        assert_eq!(e.normalize_value(-0.25), 0.75);
        assert_eq!(e.normalize_value(1.25), 0.25);
        assert_eq!(e.normalize_value(1e-13), 0.0);
        assert_eq!(e.map_value(1.0 - 1e-13), 1.0);
        assert_eq!(empty(1.0).normalize_value(0.5), 0.0);
    }

    #[test]
    fn complement_cases() {
        let mut e = empty(2.0);
        e.complement();
        assert_eq!(e, PeriodicExtent1d::full(2.0));
        e.complement();
        assert!(e.is_empty());
        let mut p = pe(0.3, 0.3);
        p.complement();
        assert!(p.is_full_period());
        let mut i = pe(0.2, 0.6);
        i.complement();
        assert_eq!((i.min(), i.max()), (0.6, 0.2));
    }

    #[test]
    fn contains() {
        assert!(pe(0.2, 0.6).contains_value(0.4));
        assert!(!pe(0.2, 0.6).contains_value(0.7));
        assert!(pe(0.8, 0.2).contains_value(0.9));
        assert!(pe(0.8, 0.2).contains_value(0.1));
        assert!(!pe(0.8, 0.2).contains_value(0.5));
        assert!(pe(0.5, 0.5).contains_value(0.5));
        assert!(!empty(1.0).contains_value(0.5));
    }

    #[test]
    fn add_interval_cases() {
        let mut e = pe(0.2, 0.4);
        e.add_interval(0.3, 0.6, true).unwrap();
        assert_eq!((e.min(), e.max()), (0.2, 0.6));
        // disjoint: error, unchanged
        let mut e = pe(0.2, 0.4);
        assert!(e.add_interval(0.6, 0.7, true).is_err());
        assert_eq!(e, pe(0.2, 0.4));
        // seam crossing
        let mut e = pe(0.2, 0.4);
        e.add_interval(0.9, 0.3, true).unwrap();
        assert_eq!((e.min(), e.max()), (0.9, 0.4));
        // case 2 mapped to 1, disjoint restores
        let mut e = pe(0.8, 0.1);
        assert!(e.add_interval(0.3, 0.5, true).is_err());
        assert_eq!(e, pe(0.8, 0.1));
        // out of range
        assert!(pe(0.2, 0.4).add_interval(1.5, 0.3, true).is_err());
        // full
        let mut e = pe(0.2, 0.4);
        e.add_interval(0.0, 1.0, true).unwrap();
        assert!(e.is_full_period());
        // an empty extent takes the interval (WR-6; upstream: the full period)
        let mut e = empty(1.0);
        e.add_interval(0.2, 0.3, true).unwrap();
        assert!(!e.is_full_period());
        assert_eq!((e.min(), e.max()), (0.2, 0.3));
    }

    #[test]
    fn set_min_max_cases() {
        let mut e = pe(0.1, 0.2);
        e.set_min_max(0.5, 0.5, None, true).unwrap();
        assert_eq!(e, pe(0.5, 0.5));
        e.set_min_max(0.5, 0.5, Some(2.0), false).unwrap();
        assert_eq!(e, PeriodicExtent1d::full(2.0));
        let r = e.set_min_max(-0.5, 0.5, None, false);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
        assert_eq!((e.min(), e.max()), (-0.5, 0.5));
    }

    #[test]
    fn containment_and_disjoint() {
        assert!(pe(0.3, 0.4).is_contained_by(&pe(0.2, 0.6)));
        assert!(!pe(0.3, 0.7).is_contained_by(&pe(0.2, 0.6)));
        assert!(pe(0.9, 0.1).is_contained_by(&pe(0.8, 0.2)));
        assert!(pe(0.85, 0.9).is_contained_by(&pe(0.8, 0.2)));
        assert!(!pe(0.8, 0.2).is_contained_by(&pe(0.1, 0.9)));
        assert!(pe(0.1, 0.2).are_disjoint(&pe(0.3, 0.4)));
        assert!(!pe(0.1, 0.3).are_disjoint(&pe(0.3, 0.4)));
        assert!(!pe(0.1, 0.9).are_disjoint(&pe(0.3, 0.4)));
        assert!(pe(0.1, 0.9).are_disjoint(&empty(1.0)));
    }

    #[test]
    fn mid_cases() {
        assert_eq!(pe(0.2, 0.6).mid(), 0.4);
        assert!((pe(0.8, 0.1).mid() - 0.95).abs() < 1e-15);
        assert!((pe(0.9, 0.2).mid() - 0.05).abs() < 1e-15);
        assert_eq!(empty(1.0).mid(), 0.0);
    }

    #[test]
    fn wr6_empty_add_interval_sets_exact_interval() {
        let mut e = empty(1.0);
        e.add_interval(0.2, 0.3, true).unwrap();
        assert!(!e.is_full_period());
        assert!(!e.is_empty());
        assert_eq!((e.min(), e.max()), (0.2, 0.3));

        e.add_interval(0.3, 0.6, true).unwrap();
        assert_eq!((e.min(), e.max()), (0.2, 0.6));
    }

    #[test]
    fn wr6_empty_add_interval_crossing_seam() {
        let mut e = empty(1.0);
        e.add_interval(0.8, 0.2, true).unwrap();
        assert!(!e.is_full_period());
        assert!(!e.is_empty());
        assert!(e.crosses_seam());
        assert_eq!((e.min(), e.max()), (0.8, 0.2));
    }

    #[test]
    fn wr6_empty_add_interval_backward() {
        let mut e = empty(1.0);
        e.add_interval(0.5, 0.2, false).unwrap();
        assert!(!e.is_full_period());
        assert!(!e.is_empty());
        assert_eq!((e.min(), e.max()), (0.2, 0.5));
    }

    #[test]
    fn wr6_empty_add_interval_full_period_span() {
        let mut e = empty(1.0);
        e.add_interval(0.0, 1.0, true).unwrap();
        assert!(e.is_full_period());
        assert_eq!((e.min(), e.max()), (0.0, 1.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
