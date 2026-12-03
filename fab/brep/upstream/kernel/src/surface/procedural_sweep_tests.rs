
    use super::*;

    /// The series enclosure holds the library's atan, and is tight.
    #[test]
    fn atan_is_enclosed() {
        for x in [0.0, 1e-9, 0.05, 0.0985, 0.19891, 0.5] {
            let e = atan_point(x);
            let y = det::atan(x);
            assert!(e.lo <= y && y <= e.hi, "{x}: {e:?} misses {y}");
            assert!(e.hi - e.lo <= 1e-13 * y + 1e-290, "{x}: {e:?} is loose");
        }
        assert_eq!(atan_point(0.6), Ivl::whole());
        assert_eq!(atan_point(-0.1), Ivl::whole());
    }

    /// The lift's error enclosed at its extreme: no sampled value exceeds it, and the
    /// densest samples come within a part in a million of it (it is no looser).
    #[test]
    fn the_lift_error_bound_is_its_maximum() {
        for half in [MAX_HALF_ANGLE, 0.1, 1e-3] {
            let tau = det::tan(0.5 * half);
            let k = 2.0 * (1.0 + tau * tau) * det::atan(tau) / tau;
            let e = |x: f64| k * x / (1.0 + x * x) - 2.0 * det::atan(x);
            let bound = lift_error_bound(tau);
            let mut most = 0.0_f64;
            for i in 0..=20_000 {
                let x = tau * f64::from(i) / 20_000.0;
                most = most.max(e(x).abs());
            }
            assert!(most <= bound, "{half}: sampled {most} past {bound}");
            assert!(
                most >= bound * (1.0 - 1e-6),
                "{half}: {bound} loose, {most}"
            );
        }
    }

    /// The offset's error enclosed: past every sampled value, within its stopping margin.
    #[test]
    fn the_offset_error_bound_holds_and_is_tight() {
        for half in [MAX_HALF_ANGLE, 0.05] {
            let tau = det::tan(0.5 * half);
            let bound = offset_error_bound(tau);
            let mut most = 0.0_f64;
            for i in 0..=20_000 {
                let x = Ivl::from(tau * f64::from(i) / 20_000.0);
                most = most.max(offset_error_sq(tau, x).mid().sqrt());
            }
            assert!(most <= bound, "{half}: sampled {most} past {bound}");
            assert!(
                most >= bound * (1.0 - 2.0 * SUP_REL),
                "{half}: {bound} loose, {most}"
            );
        }
    }

    #[test]
    fn hostile_definitions_are_refused() {
        let line = BSplineCurve::create_line_segment(
            3,
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(5.0, 0.0, 1.0),
        )
        .unwrap();
        let z = Vec3::new(0.0, 0.0, 1.0);
        let motion = ScrewMotion::new(Point3::ZERO, z, 1.5, None).unwrap();
        let ok = ProceduralSweep::create(&line, motion.clone(), &[0.0, 0.5, 1.0], &[0.25, 0.25]);
        assert!(ok.is_ok_and(|s| s.bound() > 0.0));
        for (stations, halves) in [
            (vec![0.0], vec![]),
            (vec![0.0, 0.0], vec![0.25]),
            (vec![1.0, 0.0], vec![0.25]),
            (vec![0.0, f64::NAN], vec![0.25]),
            (vec![0.0, 1.0], vec![0.0]),
            (vec![0.0, 1.0], vec![1.0]),
            (vec![0.0, 1.0], vec![f64::NAN]),
            (vec![0.0, 1.0], vec![]),
            (vec![0.0, 1.0], vec![0.25, 0.25]),
            (vec![0.0, 0.5, 1.0], vec![0.25, 0.0]),
        ] {
            assert!(ProceduralSweep::create(&line, motion.clone(), &stations, &halves).is_err());
        }
        assert!(ScrewMotion::new(Point3::ZERO, Vec3::ZERO, 1.0, None).is_err());
        assert!(ScrewMotion::new(Point3::ZERO, z, 0.0, None).is_err());
        assert!(ScrewMotion::new(Point3::ZERO, z, f64::INFINITY, None).is_err());
        assert!(RadialLaw::new(Vec3::X, vec![], vec![]).is_err());
        assert!(RadialLaw::new(Vec3::X, vec![1.0, 0.0], vec![0.0, 0.0]).is_err());
        assert!(RadialLaw::new(Vec3::X, vec![0.0], vec![f64::NAN]).is_err());
        assert!(RadialLaw::new(Vec3::ZERO, vec![0.0], vec![0.0]).is_err());
    }

    /// Spans of different half angles: each turns by its own (the angle at a span's end
    /// is its station), and the bound is the larger half angle's, which a definition of
    /// that half angle alone has.
    #[test]
    fn each_span_keeps_its_own_half_angle() {
        let line = BSplineCurve::create_line_segment(
            3,
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(5.0, 0.0, 1.0),
        )
        .unwrap();
        let z = Vec3::new(0.0, 0.0, 1.0);
        let law = RadialLaw::new(Vec3::X, vec![0.0, 2.0], vec![0.0, 0.5]).unwrap();
        let motion = ScrewMotion::new(Point3::ZERO, z, 1.5, Some(law)).unwrap();
        // a span of 0.2 then two of 0.1: half angles 0.1 and 0.05
        let stations = [0.0, 0.2, 0.3, 0.4];
        let mixed =
            ProceduralSweep::create(&line, motion.clone(), &stations, &[0.1, 0.05, 0.05]).unwrap();
        assert_eq!(mixed.half_angles(), &[0.1, 0.05, 0.05]);
        assert_eq!(mixed.half_angle(), 0.1);
        for (t, want) in [(0.0, 0.0), (0.2, 0.2), (0.3, 0.3), (0.4, 0.4)] {
            assert!((mixed.turn_at(t).0 - want).abs() < 1e-15, "{t}");
        }
        // mid-span, the arc turns as a span of its own half angle does
        for (t0, t1, half) in [(0.0_f64, 0.2_f64, 0.1_f64), (0.2, 0.3, 0.05)] {
            let t = t0 + 0.3 * (t1 - t0);
            let s = 2.0 * (t - t0) / (t1 - t0) - 1.0;
            let want = 0.5 * (t0 + t1) + 2.0 * det::atan(det::tan(0.5 * half) * s);
            assert!((mixed.turn_at(t).0 - want).abs() < 1e-15, "{t}");
        }
        let wide = ProceduralSweep::create(&line, motion.clone(), &[0.0, 0.2], &[0.1]).unwrap();
        let narrow =
            ProceduralSweep::create(&line, motion, &[0.2, 0.3, 0.4], &[0.05, 0.05]).unwrap();
        assert!(narrow.bound() < wide.bound());
        // the floor grows with the stations' largest angle: the wide span alone has the
        // same error terms over smaller angles
        assert!(mixed.bound() >= wide.bound());
        assert!(mixed.bound() <= wide.bound() * (1.0 + 1e-6));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
