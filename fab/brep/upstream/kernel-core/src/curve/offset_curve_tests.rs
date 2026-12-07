
    use super::*;
    use crate::curve::hermite_curve::HermiteCurve;

    fn line() -> Curve {
        Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            3,
        ))
    }

    fn offset(d: f64) -> OffsetCurve {
        OffsetCurve::new(
            3,
            line(),
            Extent1d::from_min_max(0.0, 1.0),
            Vec3::new(0.0, 0.0, 2.0),
            d,
            true,
        )
        .unwrap()
    }

    #[test]
    fn huge_derivative_orders_are_rejected() {
        // fuzz: `n = 2^31` / `usize::MAX` sized the output allocation (abort)
        let c = offset(0.5);
        for n in [crate::curve::MAX_EVAL_DERIVS + 1, 1 << 31, usize::MAX] {
            assert!(matches!(
                c.evaluate(&Kernel::default(), 0.25, n, true, true),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        let e = c
            .evaluate(
                &Kernel::default(),
                0.25,
                crate::curve::MAX_EVAL_DERIVS,
                true,
                true,
            )
            .unwrap();
        assert_eq!(e.len(), crate::curve::MAX_EVAL_DERIVS + 1);
    }

    #[test]
    fn offsets_a_line_to_the_right() {
        let k = &Kernel::default();
        let c = offset(0.5);
        assert_eq!(c.offset_normal(), Vec3::new(0.0, 0.0, 1.0));
        let p = c.evaluate_point(k, 0.25).unwrap();
        // x cross z = -y: right of the curve seen from +z
        assert!((p.y + 0.5).abs() < 1e-15 && (p.x - 0.25).abs() < 1e-15);
        let e = c.evaluate(k, 0.25, 5, true, true).unwrap();
        assert_eq!(e.len(), 6);
        assert!((e[0] - p).length() < 1e-15);
        assert!((e[1] - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-12);
        assert_eq!(e[4], Vec3::new(0.0, 0.0, 0.0));
    }

    #[test]
    fn reverse_and_trim() {
        let k = &Kernel::default();
        let mut c = offset(0.5);
        let p = c.evaluate_point(k, 0.25).unwrap();
        let ivl = c.reverse_parameterization(&Extent1d::from_min_max(0.0, 0.5));
        assert_eq!((ivl.min(), ivl.max()), (0.5, 1.0));
        assert!(c.is_reversed());
        let q = c.evaluate_point(k, 0.75).unwrap();
        assert!((p - q).length() < 1e-15);
        let d = c.evaluate(k, 0.75, 1, true, true).unwrap();
        assert!(d[1].x < 0.0);
        c.trim(&Extent1d::from_min_max(0.2, 0.4), false).unwrap();
        assert_eq!(c.natural_interval(), Extent1d::from_min_max(0.2, 0.4));
        let mut bad = offset(0.5);
        bad.interval = Extent1d::from_min_max(-1.0, 1.0);
        let err = bad
            .trim(&Extent1d::from_min_max(0.0, 1.0), false)
            .unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::IntervalOutsideBase)
        );
        assert_eq!(crate::error::upstream_status(&err), Some(1001));
    }

    #[test]
    fn equality_copy_and_types() {
        let k = &Kernel::default();
        let a = offset(0.5);
        let b = a.copy().unwrap();
        assert!(a.approx_eq(k, &b).unwrap());
        assert!(!a.approx_eq(k, &offset(0.6)).unwrap());
        assert!(a.is_kind_of(OffsetCurve::TYPE));
        assert!(a.is_kind_of(crate::curve::curve::p2::TYPE));
        assert!(!a.is_kind_of(HermiteCurve::TYPE));
        assert_eq!(a.type_string(), "SmOffsetCurve_TYPE");
        assert_eq!(a.class_string(), "SmOffsetCurve");
        let err = OffsetCurve::empty().evaluate_point(k, 0.0).unwrap_err();
        assert_eq!(err.curve_failure(), Some(&CurveFailure::OffsetWithoutBase));
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR_NULL_POINTER)
        );
    }

    #[test]
    fn evolute_point_gets_a_tangent_from_the_second_derivative() {
        let k = &Kernel::default();
        // y = x^2 as a quadratic Bezier; at x = 0.5 the radius of curvature is sqrt(2)
        let mut cur = crate::nurbs::nurbs_crv::allocate_nurb_curve(2, 2, 5).unwrap();
        for (d, s) in cur
            .cpts_mut()
            .iter_mut()
            .zip([[-1.0, 1.0], [0.0, -1.0], [1.0, 1.0]])
        {
            d.x = s[0];
            d.y = s[1];
            d.z = 0.0;
            d.w = crate::nurbs::math::NOW;
        }
        cur.knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        let base = Curve::from(crate::nurbs::b_spline_curve::BSplineCurve::from_nurb(
            cur, 3, false,
        ));
        let c = OffsetCurve::new(
            3,
            base,
            Extent1d::from_min_max(0.0, 1.0),
            Vec3::new(0.0, 0.0, 1.0),
            -core::f64::consts::SQRT_2,
            false,
        )
        .unwrap();
        let exact = c.evaluate(k, 0.75, 2, true, false).unwrap();
        assert!(exact[1].length() < 1e-13);
        let fixed = c.evaluate(k, 0.75, 2, true, true).unwrap();
        let new_len = 1.1 * EFF_ZERO * (1.0 + fixed[0].max_dimension());
        assert!((fixed[1].length() - new_len).abs() < 1e-24);
        // past the middle the tangent is opposite to the 2nd derivative
        assert!(fixed[1].dot(fixed[2]) < 0.0);
        // one derivative: recursion with two
        let one = c.evaluate(k, 0.75, 1, true, true).unwrap();
        assert_eq!(one[1], fixed[1]);
    }

    #[test]
    fn parallel_normal_fails() {
        let k = &Kernel::default();
        let c = OffsetCurve::new(
            3,
            line(),
            Extent1d::from_min_max(0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
            0.5,
            false,
        )
        .unwrap();
        let err = c.evaluate_point(k, 0.5).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::NoOffsetDirection { t: 0.5 })
        );
        assert_eq!(crate::error::upstream_status(&err), Some(1001));
        assert!(c.evaluate(k, 0.5, 2, true, true).is_err());
    }

    #[test]
    fn zero_tangent_names_the_parameter_asked() {
        // a base curve that stays at one point: its tangent is zero at the parameter and
        // at the finite-difference retry beside it
        let k = &Kernel::default();
        let p = Vec3::new(1.0, 2.0, 0.0);
        let point = Curve::from(HermiteCurve::new(p, Vec3::ZERO, p, Vec3::ZERO, 3));
        let c = OffsetCurve::new(
            3,
            point,
            Extent1d::from_min_max(0.0, 1.0),
            Vec3::new(0.0, 0.0, 1.0),
            0.5,
            false,
        )
        .unwrap();
        for t in [0.25, 1.0] {
            let err = c.evaluate_point(k, t).unwrap_err();
            assert_eq!(
                err.curve_failure(),
                Some(&CurveFailure::NoOffsetDirection { t }),
                "{err:?}"
            );
            assert_eq!(crate::error::upstream_status(&err), Some(1001));
            let err = c.evaluate(k, t, 1, true, true).unwrap_err();
            assert_eq!(
                err.curve_failure(),
                Some(&CurveFailure::NoOffsetDirection { t }),
                "{err:?}"
            );
        }
    }

    #[test]
    fn reversed_offset_curve_reports_knots_in_order_and_respects_interval() {
        let k = &Kernel::default();
        // A quadratic B-spline on [0, 2] with knots 0 (x3), 0.5 (x2), 1 (x1), 2 (x3).
        let mut cur = crate::nurbs::nurbs_crv::allocate_nurb_curve(5, 2, 8).unwrap();
        cur.knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 2.0, 2.0, 2.0]);
        let base = Curve::from(crate::nurbs::b_spline_curve::BSplineCurve::from_nurb(
            cur, 3, false,
        ));
        let mut c = OffsetCurve::new(
            3,
            base,
            Extent1d::from_min_max(0.0, 2.0),
            Vec3::new(0.0, 0.0, 1.0),
            0.0,
            false,
        )
        .unwrap();

        // Before reversal: knots are [0.0, 0.5, 1.0, 2.0] with mults [3, 2, 1, 3].
        let (knots, mults) = c.knots(k, None).unwrap();
        assert_eq!(knots, vec![0.0, 0.5, 1.0, 2.0]);
        assert_eq!(mults, vec![3, 2, 1, 3]);

        // Reverse the offset curve parameterisation.
        let _ = c.reverse_parameterization(&Extent1d::from_min_max(0.0, 2.0));

        // When reversed, knots are 0, 1, 1.5, 2 with multiplicities 3, 1, 2, 3.
        let (rev_knots, rev_mults) = c.knots(k, None).unwrap();
        assert_eq!(rev_knots, vec![0.0, 1.0, 1.5, 2.0]);
        assert_eq!(rev_mults, vec![3, 1, 2, 3]);

        // Querying interval [1.25, 1.75] should find the knot at 1.5 with multiplicity 2.
        let (sub_knots, sub_mults) = c
            .knots(k, Some(&Extent1d::from_min_max(1.25, 1.75)))
            .unwrap();
        assert_eq!(sub_knots, vec![1.5]);
        assert_eq!(sub_mults, vec![2]);

        // A knot at 0.3 on [0.0, 1.0] reverses to 0.7. Querying [0.7, 0.7] must include it despite roundoff.
        let mut cur_unit = crate::nurbs::nurbs_crv::allocate_nurb_curve(2, 1, 4).unwrap();
        cur_unit
            .knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.3, 1.0, 1.0]);
        let base_unit = Curve::from(crate::nurbs::b_spline_curve::BSplineCurve::from_nurb(
            cur_unit, 3, false,
        ));
        let mut c_unit = OffsetCurve::new(
            3,
            base_unit,
            Extent1d::from_min_max(0.0, 1.0),
            Vec3::new(0.0, 0.0, 1.0),
            0.0,
            false,
        )
        .unwrap();
        let _ = c_unit.reverse_parameterization(&Extent1d::from_min_max(0.0, 1.0));
        let (pt_knots, pt_mults) = c_unit
            .knots(k, Some(&Extent1d::from_min_max(0.7, 0.7)))
            .unwrap();
        assert_eq!(pt_knots, vec![0.7]);
        assert_eq!(pt_mults, vec![1]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
