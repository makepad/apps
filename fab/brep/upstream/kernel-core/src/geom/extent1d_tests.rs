
    use super::*;
    use crate::math::BOUNDED_INFINITE_PARAM;

    #[test]
    fn construct_and_access() {
        let e = Extent1d::from_min_max(3.0, 1.0);
        assert_eq!((e.min(), e.max()), (1.0, 3.0));
        assert_eq!(e.mid(), 2.0);
        assert_eq!(e.length(), 2.0);
        assert_eq!(Extent1d::from_min_max(-5.0, 1.0).max_dimension(), 5.0);
        assert!(Extent1d::new().is_init());
        assert!(Extent1d::new().has_negative_length());
        assert!(e.is_defined());
        assert!(!Extent1d::from_raw(UNDEF_DOUBLE, 0.0).is_defined());
        assert!(e.t_left_eval(2.0));
        assert!(!e.t_left_eval(2.5));
    }

    #[test]
    fn add_clamp_snap_evaluate() {
        let mut e = Extent1d::new();
        e.add_value(2.0);
        e.add_value(-1.0);
        assert_eq!((e.min(), e.max()), (-1.0, 2.0));
        assert_eq!(e.clamp_value(5.0), 2.0);
        assert_eq!(e.clamp_value(-5.0), -1.0);
        assert_eq!(e.snap_value(1.9, 0.2), 2.0);
        assert_eq!(e.snap_value(0.5, 0.2), 0.5);
        assert_eq!(e.evaluate(0.0), -1.0);
        assert_eq!(e.evaluate(1.0), 2.0);
        assert_eq!(e.evaluate(0.5), 0.5);
        let inv = e.inversion(0.5);
        assert!(inv.is_success());
        assert_eq!(inv.parameter, Some(0.5));
        let out = e.inversion(5.0);
        assert!(!out.is_success());
        assert_eq!(out.parameter, Some(2.0));
        assert_eq!(Extent1d::from_value(1.0).inversion(2.0).parameter, None);
    }

    #[test]
    fn setters() {
        let mut e = Extent1d::from_min_max(0.0, 1.0);
        assert!(e.set_min_max(2.0, 1.0).is_err());
        assert_eq!((e.min(), e.max()), (0.0, 1.0));
        assert!(e.set_min(2.0).is_err());
        assert!(e.set_max(-1.0).is_err());
        assert!(e.set_min(0.5).is_ok());
        assert!(e.set_max(0.5).is_ok());
        assert_eq!((e.min(), e.max()), (0.5, 0.5));
    }

    #[test]
    fn set_operations() {
        let a = Extent1d::from_min_max(0.0, 2.0);
        let b = Extent1d::from_min_max(1.0, 3.0);
        assert_eq!(a.union(&b), Extent1d::from_min_max(0.0, 3.0));
        assert_eq!(a.intersect(&b).ok(), Some(Extent1d::from_min_max(1.0, 2.0)));
        let c = Extent1d::from_min_max(5.0, 6.0);
        let disjoint = a.intersect(&c).unwrap_err();
        assert_eq!(
            disjoint.geom_failure(),
            Some(&crate::error::geom::GeomFailure::Disjoint {
                a: [0.0, 2.0],
                b: [5.0, 6.0]
            })
        );
        assert_eq!(disjoint.upstream_status(), Some(crate::error::SM_ERR));
        assert!(a.are_disjoint(&c, 0.0));
        assert!(!a.are_disjoint(&Extent1d::from_min_max(2.0, 3.0), 0.0));
        assert_eq!(a.distance_from(-1.0), 1.0);
        assert_eq!(a.distance_from(1.0), 0.0);
        assert!(Extent1d::from_min_max(0.5, 1.0).is_contained_by(&a, 0.0));
        assert!(a.are_equal(&Extent1d::from_min_max(0.1, 2.0), -0.2));
        assert!(a.are_same(&Extent1d::from_min_max(1e-13, 2.0)));
    }

    #[test]
    fn expand_scale_negate_translate() {
        let mut e = Extent1d::from_min_max(1.0, 3.0);
        e.expand_absolute(1.0);
        assert_eq!((e.min(), e.max()), (0.0, 4.0));
        e.expand_relative(0.5);
        assert_eq!((e.min(), e.max()), (-2.0, 6.0));
        e.scale(-1.0);
        assert_eq!((e.min(), e.max()), (-6.0, 2.0));
        e.negate();
        assert_eq!((e.min(), e.max()), (-2.0, 6.0));
        let mut u = Extent1d::new();
        u.set_unbounded();
        u.translate(5.0);
        assert_eq!(u.min(), -INFINITE_PARAMETER);
        assert!(!u.is_bounded());
        assert_eq!(u.boundary_type(), BoundaryType::Unbounded);
    }

    #[test]
    fn classify_and_boundary() {
        let e = Extent1d::from_min_max(0.0, 1.0);
        assert_eq!(e.classify_point(0.0, EFF_ZERO), ExtentPointType::Start);
        assert_eq!(e.classify_point(1.0, EFF_ZERO), ExtentPointType::End);
        assert_eq!(e.classify_point(0.5, EFF_ZERO), ExtentPointType::Inside);
        assert_eq!(e.classify_point(2.0, EFF_ZERO), ExtentPointType::Outside);
        assert_eq!(
            Extent1d::from_value(0.0).classify_point(0.0, EFF_ZERO),
            ExtentPointType::Both
        );
        assert_eq!(e.is_value_on_boundary(1.0, EFF_ZERO), (true, 0.0));
        assert!(Extent1d::from_value(1.0).is_degenerate(0.0));
    }

    #[test]
    fn approximate() {
        let mut e = Extent1d::from_raw(-INFINITE_PARAMETER, 5.0);
        let a = e.approximate_unbounded(0.0, BOUNDED_INFINITE_PARAM);
        assert_eq!((a.min(), a.max()), (5.0 - 66.0, 5.0));
        e.set_unbounded();
        let (a, x) = e.approximate_unbounded_expanded(0.0, 12.0);
        assert_eq!((a.min(), a.max()), (-12.0, 12.0));
        assert_eq!(x, Some(Extent1d::from_min_max(-13.0, 13.0)));
        let b = Extent1d::from_min_max(1.0, 2.0);
        assert_eq!(b.approximate_unbounded(0.0, 33.0), b);
    }

    #[test]
    fn periodic() {
        let e = Extent1d::from_min_max(0.0, 2.0);
        assert_eq!(e.periodic_wrap(4.5), 0.5);
        assert_eq!(e.periodic_wrap(-1.0), 1.0);
        // Whole periods out: below lands on `min`, above on `max`.
        assert_eq!(e.periodic_wrap(-4.0), 0.0);
        assert_eq!(e.periodic_wrap(6.0), 2.0);
        // One period out by a quotient that rounds above 1 still takes one step.
        let e = Extent1d::from_min_max(-1.0, 0.945_266_454_097_540_8);
        assert_eq!(e.periodic_wrap(-2.945_266_454_097_541), -1.0);
        // Many periods out wraps in one step (the period-at-a-time loop never ended).
        let short = Extent1d::from_min_max(0.0, 1e-6);
        for v in [1e9, -1e9, 12_345.678_9] {
            let w = short.periodic_wrap(v);
            assert!((0.0..=1e-6).contains(&w), "{v} wrapped to {w}");
        }
        let full = Extent1d::from_min_max(0.0, 360.0);
        let r = full
            .intersect_periodic(&Extent1d::from_min_max(-90.0, 90.0), 360.0, false)
            .unwrap_or_default();
        assert_eq!(r, vec![Extent1d::from_min_max(-90.0, 90.0)]);
        let r = full
            .intersect_periodic(&Extent1d::from_min_max(-90.0, 90.0), 360.0, true)
            .unwrap_or_default();
        assert_eq!(
            r,
            vec![
                Extent1d::from_min_max(0.0, 90.0),
                Extent1d::from_min_max(270.0, 360.0)
            ]
        );
        let q = Extent1d::from_min_max(0.0, 90.0);
        let c = q.contains_periodic_value(370.0, 360.0, -1.0);
        assert!(c.contained);
        assert_eq!(c.periodic_value, 10.0);
        assert_eq!(q.clamp_periodic_value(200.0, 360.0, -1.0), 90.0);
        assert!(full.is_closed(360.0));
        assert!(q.is_value_on_periodic_boundary(360.0, 360.0, EFF_ZERO).0);
        assert!(q.are_disjoint_periodic(&Extent1d::from_min_max(100.0, 200.0), 360.0, -1.0));
        assert!(q
            .intersect_periodic(&Extent1d::from_min_max(100.0, 200.0), 0.0, false)
            .is_err());
    }

    #[test]
    fn issue_1518_value_past_start_moves_down_a_period() {
        // An interval shorter than the tolerance (1e-4 degrees), and a value 3e-5 past
        // its start given a period up: the C++ returns the start (-10).
        let q = Extent1d::from_min_max(-10.0, -10.0 + 7.0e-5);
        let v = 350.0 + 3.0e-5;
        let c = q.contains_periodic_value(v, 360.0, -1.0);
        assert!(c.contained);
        assert_eq!(c.periodic_value, v - 360.0);
        assert!((c.dist_to_min - 3.0e-5).abs() < 1e-12);
        assert_eq!(q.clamp_periodic_value(v, 360.0, -1.0), v - 360.0);

        // a value within the tolerance below the start keeps its place a period down
        // (the C++: the start, 0)
        let r = Extent1d::from_min_max(0.0, 90.0);
        let w = 360.0 - 5.0e-5;
        let c = r.contains_periodic_value(w, 360.0, -1.0);
        assert!(c.contained);
        assert_eq!(c.periodic_value, w - 360.0);
        // its distance to the start is a distance, not the signed offset -5e-5
        assert!((c.dist_to_min - 5.0e-5).abs() < 1e-12, "{}", c.dist_to_min);
    }

    #[test]
    fn periodic_containment_preserves_trim_endpoints_and_boundary_distances() {
        let full = Extent1d::from_min_max(0.0, 360.0);
        assert_eq!(
            full.contains_periodic_value(-5e-13, 360.0, -1.0)
                .periodic_value,
            -5e-13
        );
        for endpoint in [0.0, 360.0] {
            assert_eq!(
                full.contains_periodic_value(endpoint, 360.0, -1.0)
                    .periodic_value,
                endpoint
            );
        }
        // A trim from 90 - epsilon to 91 spans 1 + epsilon degrees,
        // not its 359 - epsilon degree complement.
        let shifted = Extent1d::from_min_max(90.0, 450.0);
        let start = 90.0 - 1e-9;
        assert_eq!(
            shifted
                .contains_periodic_value(start, 360.0, -1.0)
                .periodic_value,
            start
        );
        let long = Extent1d::from_min_max(0.0, 400.0);
        let (on, distance) = long.is_value_on_periodic_boundary(-1e-6, 360.0, 1e-4);
        assert!(on);
        assert!((distance - 1e-6).abs() < 1e-12);
    }

    #[test]
    fn clamp_vector() {
        let mut nd = ExtentNd::new(3);
        if let Some(e) = nd.get_mut(0) {
            *e = Extent1d::from_min_max(0.0, 1.0);
        }
        if let Some(e) = nd.get_mut(1) {
            *e = Extent1d::from_min_max(0.0, 2.0);
        }
        if let Some(e) = nd.get_mut(2) {
            e.set_unbounded();
        }
        let mut out = vec![9.0];
        let mut counts = vec![5];
        let r = nd.clamp_vector(
            &[2.0, 3.0, 7.0],
            Some(&[false, true, false]),
            &mut out,
            Some(&mut counts),
        );
        assert_eq!(r.ok(), Some(true));
        assert_eq!(out, vec![1.0, 1.0, 0.0]);
        assert_eq!(counts, vec![6, 0, 0]);
        assert!(nd.clamp_vector(&[1.0], None, &mut out, None).is_err());
        assert_eq!(nd.get(5), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
