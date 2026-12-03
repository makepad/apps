
    use super::*;
    use crate::math::det;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    #[test]
    fn affine_point_enclosure_uses_actual_right_value_at_a_jump() {
        use crate::nurbs::math::CPoint;
        let net = crate::nurbs::crv_basic::Curve::new(
            vec![
                CPoint::new(100.0, 0.0, 0.0, 1.0),
                CPoint::new(1.0, 0.0, 0.0, 1.0),
                CPoint::new(20.0, 0.0, 0.0, 2.0),
                CPoint::new(10.0, 1.0, 0.0, 1.0),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0, 2.0, 2.0],
        )
        .unwrap();
        let curve = Curve::from(BSplineCurve::from_nurb(net, 3, true));
        let at = affine_projected_point_enclosure(&curve, 1.0, Vec3::ZERO, Vec3::Z).unwrap();
        assert!(at.lo <= 10.0 && at.hi >= 10.0 && at.lo > 9.0);
        let left = affine_projected_point_enclosure(
            &curve,
            f64::from_bits(1.0_f64.to_bits() - 1),
            Vec3::ZERO,
            Vec3::Z,
        )
        .unwrap();
        assert!(left.lo < 1.000001 && left.hi < 1.000001);
        let end = affine_projected_point_enclosure(&curve, 2.0, Vec3::ZERO, Vec3::Z).unwrap();
        assert!(end.lo <= 101.0_f64.sqrt() && end.hi >= 101.0_f64.sqrt());
        assert!(affine_projected_point_enclosure(&curve, 3.0, Vec3::ZERO, Vec3::Z).is_none());
        let line = Curve::from(crate::curve::line::Line::infinite(
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::X * 2.0,
            3,
            false,
        ));
        let metric = affine_projected_point_enclosure(&line, 0.5, Vec3::ZERO, Vec3::Z).unwrap();
        assert!(metric.lo <= 8.0_f64.sqrt() && metric.hi >= 8.0_f64.sqrt());
    }

    /// Native Line jets preserve the mapped evaluator and derivative orientation.
    #[test]
    fn native_line_jets_follow_stored_mapping() {
        use crate::curve::line::Line;
        for curve in [
            Curve::from(Line::from_points(
                Vec3::new(1.0, 2.0, 3.0),
                Vec3::new(5.0, 4.0, 3.0),
                3,
            )),
            Curve::from(Line::infinite(
                Vec3::new(1.0, 2.0, 3.0),
                Vec3::X * 2.0,
                3,
                false,
            )),
            Curve::from(Line::infinite(
                Vec3::new(1.0, 2.0, 3.0),
                Vec3::X * 2.0,
                3,
                true,
            )),
        ] {
            let definition = of_line(&curve, Extent1d::from_min_max(0.0, 1.0)).unwrap();
            let (point, derivative) = definition.jet_over(Ivl::from(0.25));
            let actual = curve
                .evaluate(&crate::Kernel::default(), 0.25, 1, true, true)
                .unwrap();
            for (bound, value) in point
                .into_iter()
                .zip([actual[0].x, actual[0].y, actual[0].z])
            {
                assert!(bound.lo <= value && value <= bound.hi);
            }
            for (bound, value) in
                derivative
                    .into_iter()
                    .zip([actual[1].x, actual[1].y, actual[1].z])
            {
                assert!(bound.lo <= value && value <= bound.hi);
            }
        }
    }
    /// Exact identities must survive unlike-term cancellation at any in-range magnitude;
    /// a product out of the exact range (one that overflows, a subnormal or non-finite
    /// factor) is not shown zero, so the trim is not shown rectangular.
    #[test]
    fn exact_trim_products_keep_extreme_identity() {
        for x in [det::powi(2.0_f64, 1000), det::powi(2.0_f64, -480), 0.1, 1.0] {
            assert!(exact_four_products_zero([
                (x, 2.0, false),
                (x, 3.0, false),
                (x, 4.0, true),
                (x, 1.0, true)
            ]));
            assert!(!exact_four_products_zero([
                (x, 2.0, false),
                (x, 3.0, false),
                (x, 4.0, true),
                (x, 0.0, true)
            ]));
        }
        // 1e16 + 1 - 1e16 - 1 rounds to -1 left to right; exactly it is zero
        assert!(exact_four_products_zero([
            (1e16, 1.0, false),
            (1.0, 1.0, false),
            (1e16, 1.0, true),
            (1.0, 1.0, true)
        ]));
        for x in [f64::MAX, f64::from_bits(1)] {
            assert!(!exact_four_products_zero([
                (x, 2.0, false),
                (x, 3.0, false),
                (x, 4.0, true),
                (x, 1.0, true)
            ]));
        }
        assert!(!exact_four_products_zero([(f64::INFINITY, 0.0, false); 4]));
    }

    /// A product that could underflow (`1e-160 * 1e-160`, below `2^-968`) is out of the
    /// exact range: the sum is not shown zero, though it cancels.
    #[test]
    fn exact_trim_products_refuse_an_out_of_range_product() {
        assert!(!exact_four_products_zero([
            (1e-160, 1e-160, false),
            (1e-160, 1e-160, true),
            (0.0, 0.0, false),
            (0.0, 0.0, false)
        ]));
        assert!(exact_four_products_zero([
            (1e-140, 1e-140, false),
            (1e-140, 1e-140, true),
            (0.0, 0.0, false),
            (0.0, 0.0, false)
        ]));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
