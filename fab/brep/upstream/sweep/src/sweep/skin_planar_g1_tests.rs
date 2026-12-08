
    use super::*;
    use crate::math::Vec2;
    use crate::nurbs::crv_adv::p2::SumDiff;
    use crate::nurbs::knots::Side;
    use crate::nurbs::srf_basic::Direction;
    use crate::nurbs::srf_tool::p1::extract_iso_crv;

    fn frame(z: f64) -> Frame {
        Frame {
            origin: [0.0, 0.0, z],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        }
    }

    fn assert_rims(net: &Net, curves: &[Curve; 2]) {
        for (u, expected) in [0.0, 1.0].into_iter().zip(curves) {
            let rim = extract_iso_crv(net, u, Direction::V).unwrap();
            let difference = rim.sum_diff(expected, SumDiff::Minus).unwrap();
            // With positive weights the difference lies in its control hull, so this
            // bounds its distance from zero over the whole rim, not just at stations.
            for p in difference.cpts() {
                assert!(p.w.is_finite() && p.w > 0.0);
                assert!(p.to_euclid().length() < 1e-10, "rim difference: {p:?}");
            }
        }
    }

    #[test]
    fn a_polynomial_and_a_semicircle_make_a_smooth_wall_through_both_rims() {
        let arc = Seg2::Arc {
            center: Vec2::new(0.0, 0.0),
            radius: 8.0,
            start: -std::f64::consts::FRAC_PI_2,
            sweep: std::f64::consts::PI,
        };
        let line = Seg2::Line {
            a: Vec2::new(1.0, -8.0),
            b: Vec2::new(1.0, 8.0),
        };
        let a = section_curve(&frame(0.0), &line).unwrap();
        let b = section_curve(&frame(30.0), &arc).unwrap();
        assert_eq!(b.knots().iter().filter(|&&v| v == 0.5).count(), 2);
        let d = Vec3::new(0.0, 0.0, 10.0);
        for (curves, d) in [([a.clone(), b.clone()], d), ([b, a], -d)] {
            for (end, u, side) in [
                (DerivEnd::Start, 0.0, Side::Right),
                (DerivEnd::End, 1.0, Side::Left),
            ] {
                let net = patch(compatible(curves.clone()).unwrap(), end, d).unwrap();
                assert_rims(&net, &curves);
                let left = net
                    .derivs(0.5, 0.5, Side::Right, Side::Left, true, 1, 1)
                    .unwrap();
                let right = net
                    .derivs(0.5, 0.5, Side::Right, Side::Right, true, 1, 1)
                    .unwrap();
                // Each section is C1 at v = 0.5, so their Euclidean blend has equal
                // first derivatives there, a stronger claim than equal normals.
                assert!((left[0][1] - right[0][1]).length() < 1e-10);
                assert!((left[1][0] - right[1][0]).length() < 1e-10);
                for v in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    let at_end = net.derivs(u, v, side, Side::Left, true, 1, 1).unwrap();
                    assert!((at_end[1][0] - d).length() < 1e-10);
                }
            }
        }
    }

    #[test]
    fn chord_bound_subdivides_when_only_the_control_hull_contains_zero() {
        // The chord runs along (2t−1, 0, 4t(1−t)). Its unsplit control
        // hull contains zero on the base, but the chord itself never does.
        let make = |points| Curve::new(points, 2, RUN.to_vec()).unwrap();
        let a = make(vec![CPoint::new(0.0, 0.0, 0.0, 1.0); 3]);
        let b = make(vec![
            CPoint::new(-1.0, 0.0, 0.0, 1.0),
            CPoint::new(0.0, 0.0, 2.0, 1.0),
            CPoint::new(1.0, 0.0, 0.0, 1.0),
        ]);
        let mut k = Kernel::default();
        let l = chord_scale(&k, &[a.clone(), b], Vec3::Z, Vec3::Z).unwrap();
        // The true minimum in the max norm is (sqrt(5)−1)/2, where
        // |2t−1| = 4t(1−t). No positive value follows from the unsplit hull.
        assert!(l > 0.0 && l <= (5.0_f64.sqrt() - 1.0) / 2.0);
        let coincident = [a.clone(), a];
        assert!(matches!(
            chord_scale(&k, &coincident, Vec3::Z, Vec3::Z),
            Err(SolidError::NotConverged { .. })
        ));
        // Allow the original hull but stop before the first subdivided one.
        k.set_cancel_token(crate::CancelToken::after_polls(2));
        assert!(matches!(
            chord_scale(&k, &coincident, Vec3::Z, Vec3::Z),
            Err(SolidError::Cancelled { operation: OP })
        ));
        k.set_cancel_token(crate::CancelToken::with_fuel(1));
        assert!(matches!(
            chord_scale(&k, &coincident, Vec3::Z, Vec3::Z),
            Err(SolidError::OutOfFuel { operation: OP, .. })
        ));
    }

    #[test]
    fn arc_products_keep_distinct_span_knots() {
        let arc = |sweep| Seg2::Arc {
            center: Vec2::ZERO,
            radius: 8.0,
            start: 0.0,
            sweep,
        };
        let a = section_curve(&frame(0.0), &arc(std::f64::consts::PI)).unwrap();
        let b = section_curve(&frame(30.0), &arc(4.0 * std::f64::consts::PI / 3.0)).unwrap();
        let curves = [a, b];
        let net = patch(
            compatible(curves.clone()).unwrap(),
            DerivEnd::Start,
            Vec3::Z * 10.0,
        )
        .unwrap();
        assert_rims(&net, &curves);
        for v in [1.0 / 3.0, 0.5, 2.0 / 3.0] {
            assert!(net.v_knots().contains(&v));
            let left = net
                .derivs(0.5, v, Side::Right, Side::Left, true, 1, 1)
                .unwrap();
            let right = net
                .derivs(0.5, v, Side::Right, Side::Right, true, 1, 1)
                .unwrap();
            assert!((left[0][1] - right[0][1]).length() < 1e-10);
        }
    }

    #[test]
    fn unequal_conic_weights_are_preserved_in_the_quadratic_blend() {
        let conic = |w| Seg2::Conic {
            a: Vec2::new(-1.0, 0.0),
            apex: Vec2::new(0.0, 2.0),
            b: Vec2::new(1.0, 0.0),
            w,
        };
        // The first pair is unequal but within the NLib weight pruning tolerance.
        // The second has a product weight above the general skin's solver range.
        // The third is a valid sketch conic below that range, with no product needed.
        for (wa, wb) in [(0.999_8, 1.000_2), (99.0, 50.0), (5e-6, 5e-6)] {
            let curves = [
                section_curve(&frame(0.0), &conic(wa)).unwrap(),
                section_curve(&frame(30.0), &conic(wb)).unwrap(),
            ];
            let d = Vec3::new(0.0, 0.0, 10.0);
            let a = Vec3::new(0.0, 2.0 * wa / (1.0 + wa), 0.0);
            let b = Vec3::new(0.0, 2.0 * wb / (1.0 + wb), 30.0);
            for (end, mid) in [(DerivEnd::Start, a + d * 0.5), (DerivEnd::End, b - d * 0.5)] {
                let net = patch(compatible(curves.clone()).unwrap(), end, d).unwrap();
                assert_rims(&net, &curves);
                let want = a * 0.25 + mid * 0.5 + b * 0.25;
                let got = net.eval(0.5, 0.5, Side::Right, Side::Right).unwrap();
                assert!((got - want).length() < 1e-10, "{got:?} != {want:?}");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
