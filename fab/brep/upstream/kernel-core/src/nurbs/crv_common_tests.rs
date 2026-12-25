
    use super::*;
    use crate::nurbs::knots::Side;

    fn unit_arc(start: f64, end: f64) -> Arc {
        Arc {
            center: Vec3::new(1.0, 2.0, 3.0),
            x: Vec3::new(2.0, 0.0, 0.0),
            y: Vec3::new(0.0, 3.0, 0.0),
            r: 2.0,
            start,
            end,
        }
    }

    fn point(cur: &Curve, t: f64) -> Vec3 {
        cur.eval(t, Side::Left).unwrap()
    }

    fn assert_on_circle(cur: &Curve, arc: &Arc) {
        let (u0, u1) = (cur.knots()[0], *cur.knots().last().unwrap());
        for k in 0..=20 {
            let t = u0 + (u1 - u0) * f64::from(k) / 20.0;
            let p = point(cur, t);
            let d = p - arc.center;
            assert!(
                (d.length() - arc.r).abs() < 1e-9,
                "t={t} |d|={}",
                d.length()
            );
        }
    }

    #[test]
    fn quadratic_quarter_circle() {
        let arc = unit_arc(0.0, 90.0);
        let cur = quadratic_arc_tol(&arc, 0.01).unwrap();
        assert_eq!((cur.n(), cur.degree(), cur.m()), (2, 2, 5));
        assert_eq!(cur.knots(), &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        let w = cur.cpts()[1].w;
        assert!((w - core::f64::consts::FRAC_1_SQRT_2).abs() < 1e-15);
        assert_on_circle(&cur, &arc);
    }

    #[test]
    fn full_circles_close() {
        for ctp in [ConicType::Quadratic, ConicType::Quartic, ConicType::Quintic] {
            let arc = unit_arc(30.0, 30.0);
            let cur = circ_arc(&arc, ctp).unwrap();
            let pw = cur.cpts();
            assert_eq!(pw[0], pw[cur.n()]);
            assert_on_circle(&cur, &arc);
        }
    }

    #[test]
    fn partial_arcs_lie_on_circle() {
        for ctp in [ConicType::Quadratic, ConicType::Quartic, ConicType::Quintic] {
            for (s, e) in [(0.0, 45.0), (10.0, 200.0), (-30.0, 250.0), (100.0, 50.0)] {
                let arc = unit_arc(s, e);
                let cur = circ_arc(&arc, ctp).unwrap();
                assert_on_circle(&cur, &arc);
            }
        }
    }

    #[test]
    fn weights_of_half_circle() {
        let w = circ_weights(0.0, 180.0, ConicType::Quadratic).unwrap();
        assert_eq!(w.len(), 5);
        assert_eq!(w[0], 1.0);
        assert_eq!(w[2], 1.0);
        assert!((w[1] - core::f64::consts::FRAC_1_SQRT_2).abs() < 1e-15);
    }

    #[test]
    fn zero_axis_fails() {
        let mut arc = unit_arc(0.0, 90.0);
        arc.x = Vec3::new(0.0, 0.0, 0.0);
        let e = quadratic_arc_tol(&arc, 0.01).unwrap_err();
        assert!(matches!(e.nurbs_failure(), Some(NurbsFailure::Geometry)));
    }

    /// The failure a routine reports when the input defeats it (the goldens'
    /// `cov_quartic_circ_arc_tiny_sweep_*` cases): a typed NURBS failure, with the
    /// failing routine's path, kind `InvalidInput`, the `SM_ERR` its `Sm*` callers report and
    /// the `NL_INP_ERR` number the C++ stores.
    #[test]
    fn parallel_tangents_fail_as_typed_input_failures() {
        use crate::error::{nurbs::nlib_number, ErrorKind, SM_ERR};
        let arc = Arc {
            center: Vec3::new(1.0, 2.0, 3.0),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, 1.0, 0.0),
            r: 10.0,
            start: 0.0,
            end: 1.2e-6,
        };
        for e in [
            quartic_arc_tol(&arc, DEFAULT_ANGLE_TOL).unwrap_err(),
            circ_arc(&arc, ConicType::Quartic).unwrap_err(),
        ] {
            assert_eq!(e.nurbs_failure(), Some(&NurbsFailure::Input), "{e}");
            assert!(e.is_nurbs_failure());
            assert_eq!(e.operation(), "nurbs::crv_common::quartic_arc_tol");
            assert_eq!(e.kind(), ErrorKind::InvalidInput);
            assert!(!e.is_port_failure());
            assert!(e.is_status_answer());
            assert_eq!(e.sm_status(), Some(SM_ERR));
            assert_eq!(nlib_number(&e), Some(14));
            assert_eq!(
                e.to_string(),
                "nurbs::crv_common::quartic_arc_tol: the input data is not valid"
            );
        }
    }

    #[test]
    fn ellipse_points_satisfy_equation() {
        let e = EllipseArc {
            center: Vec3::new(0.0, 0.0, 0.0),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, 1.0, 0.0),
            r1: 3.0,
            r2: 1.5,
            start: 20.0,
            end: 300.0,
        };
        for atp in [AngleType::Circle, AngleType::Ellipse] {
            for ctp in [ConicType::Quadratic, ConicType::Quartic, ConicType::Quintic] {
                let cur = elliptical_arc_ang_type_tol(&e, 0.01, atp, ctp).unwrap();
                let (u0, u1) = (cur.knots()[0], *cur.knots().last().unwrap());
                for k in 0..=10 {
                    let p = point(&cur, u0 + (u1 - u0) * f64::from(k) / 10.0);
                    let v = det::powi(p.x / 3.0, 2) + det::powi(p.y / 1.5, 2);
                    assert!((v - 1.0).abs() < 1e-9, "{atp:?} {ctp:?} {v}");
                }
            }
        }
    }

    #[test]
    fn non_finite_end_angle_is_rejected() {
        let e = EllipseArc {
            center: Vec3::new(0.0, 0.0, 0.0),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, 1.0, 0.0),
            r1: 3.0,
            r2: 1.5,
            start: 0.0,
            end: f64::INFINITY,
        };
        assert!(elliptical_arc_tol(&e, 0.0, ConicType::Quadratic).is_err());
    }

    #[test]
    fn optional_elliptical_arc_work_preserves_exact_output_and_stops_actual_turns() {
        let arc = EllipseArc {
            center: Vec3::ZERO,
            x: Vec3::X,
            y: Vec3::Y,
            r1: 3.0,
            r2: 1.5,
            start: 0.0,
            end: 360.0,
        };
        let ordinary = elliptical_arc_tol(&arc, 0.01, ConicType::Quadratic).unwrap();
        let work = ProofWork::new(2_000);
        let observed =
            elliptical_arc_tol_with_work(&arc, 0.01, ConicType::Quadratic, Some(&work)).unwrap();
        assert_eq!(observed.cpts(), ordinary.cpts());
        assert_eq!(observed.knots(), ordinary.knots());
        assert_eq!(observed.array_sizes(), (8, 11));
        assert!(!work.is_disabled());
        let many_turns = EllipseArc {
            end: 360.0 * 10_000.0,
            ..arc
        };
        assert!(matches!(
            elliptical_arc_tol_with_work(&many_turns, 0.01, ConicType::Quadratic, Some(&work)),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert!(work.is_disabled());
        // No global allowance affects the original public constructor.
        assert_eq!(
            elliptical_arc_tol(&arc, 0.01, ConicType::Quadratic)
                .unwrap()
                .cpts(),
            ordinary.cpts()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
