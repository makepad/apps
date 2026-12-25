
    use super::*;
    use crate::curve::hermite_curve::HermiteCurve;

    fn hermite(p1: [f64; 3], d1: [f64; 3], p2: [f64; 3], d2: [f64; 3]) -> Curve {
        Curve::from(HermiteCurve::new(
            Vec3::from_array(p1),
            Vec3::from_array(d1),
            Vec3::from_array(p2),
            Vec3::from_array(d2),
            3,
        ))
    }

    fn seg(a: [f64; 3], b: [f64; 3]) -> Curve {
        let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        hermite(a, d, b, d)
    }

    #[test]
    fn minimum_radius_at_a_resolved_cusp_is_zero_in_both_directions() {
        let k = Kernel::default();
        // C(t) = (t^2, t^3, 0), and the same curve traversed backwards.
        let forward = hermite([0.0; 3], [0.0; 3], [1.0, 1.0, 0.0], [2.0, 3.0, 0.0]);
        let reversed = hermite([1.0, 1.0, 0.0], [-2.0, -3.0, 0.0], [0.0; 3], [0.0; 3]);
        for (curve, end, near) in [(forward, 0.0, 1e-4), (reversed, 1.0, 1.0 - 1e-4)] {
            let mut efo = CurvePropertyEfo::new(
                &k,
                &curve,
                CurvePropertyType::MinimizeRadiusOfCurvature,
                None,
                None,
                0.0,
            );
            let mut value = FunctionValue::default();
            efo.evaluate(end, &mut value, false).unwrap();
            assert_eq!(value.f, 0.0);
            assert!(value.found_answer);
            efo.evaluate(near, &mut value, false).unwrap();
            // The radius of (t^2,t^3) is t (4 + 9 t^2)^(3/2) / 6.
            let h = 1e-4_f64;
            let expected = h * crate::math::det::powf(4.0 + 9.0 * h * h, 1.5) / 6.0;
            assert!((value.f - expected).abs() < 1e-10);
            assert!(!value.found_answer);
        }
    }

    #[test]
    fn minimum_radius_at_an_undetermined_stationary_point_remains_a_refusal() {
        let k = Kernel::default();
        // C(t) = (t^2,0,0): zero speed alone does not imply zero radius.
        let straight = hermite([0.0; 3], [0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]);
        // C(t) = (t^3,0,0): the second derivative vanishes as well.
        let stationary = hermite([0.0; 3], [0.0; 3], [1.0, 0.0, 0.0], [3.0, 0.0, 0.0]);
        for curve in [straight, stationary] {
            let mut efo = CurvePropertyEfo::new(
                &k,
                &curve,
                CurvePropertyType::MinimizeRadiusOfCurvature,
                None,
                None,
                0.0,
            );
            let mut value = FunctionValue::default();
            assert!(efo.evaluate(0.0, &mut value, false).is_err());
            assert!(!value.found_answer);
        }
    }

    #[test]
    fn projected_maximum_equation_has_its_actual_derivative() {
        use crate::geom::local_solve1d::{EvalFunction, FunctionValue};
        use crate::math::Vec3;
        use crate::nurbs::b_spline_curve::BSplineCurve;

        let k = Kernel::default();
        let curve = Curve::from(BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X).unwrap());
        // C(t) = (t, 0, 0), P = 0, N = (0, 0, s): the maximum's signed stationary
        // equation is F(t) = -s^2 t, so F'(t) = -s^2 exactly.
        for scale in [0.5, 1.0, 2.0] {
            let vectors = [Vec3::ZERO, Vec3::Z * scale];
            let mut evaluator = CurvePropertyEfo::new(
                &k,
                &curve,
                CurvePropertyType::ProjectedPointMaximize,
                None,
                Some(&vectors),
                1e-20,
            );
            for t in [0.2, 0.25, 0.3] {
                let mut value = FunctionValue::default();
                evaluator.evaluate(t, &mut value, false).unwrap();
                let close = |a: f64, b: f64| (a - b).abs() <= 1e-12 * b.abs().max(1.0);
                assert!(
                    close(value.f, -scale * scale * t),
                    "F at t={t}, scale={scale}"
                );
                assert!(
                    close(value.f_prime, -scale * scale),
                    "F' at t={t}, scale={scale}"
                );
            }
        }
    }

    #[test]
    fn chain_orders_and_reverses_hermite_links() {
        // square edges in shuffled order (reversal of a Hermite curve fails silently)
        let curves = vec![
            Some(seg([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])),
            None,
            Some(seg([1.0, 1.0, 0.0], [0.0, 1.0, 0.0])),
            Some(seg([1.0, 0.0, 0.0], [1.0, 1.0, 0.0])),
            Some(seg([5.0, 5.0, 5.0], [6.0, 5.0, 5.0])),
        ];
        let r = fix_chain_curves_list(&Kernel::default(), curves, 1e-6, true).unwrap();
        assert_eq!(r.chain_starts, vec![0, 3]);
        assert_eq!(r.origin, vec![0, 3, 2, 4]);
        assert_eq!(r.deleted, 0);
    }

    #[test]
    fn issue_2009_unreversible_link_ends_the_chain() {
        // tangency-labs/smlib 8311f8e (SmCurve::FixChainCurvesList): a curve that
        // cannot be reversed ends the chain and stays in the list (it starts the next
        // one); upstream chains it unreversed. A Hermite curve cannot be reversed.
        // Discriminating.
        let curves = || {
            vec![
                Some(seg([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])),
                Some(seg([2.0, 0.0, 0.0], [1.0, 0.0, 0.0])),
            ]
        };
        let on_k = Kernel::default();
        let on = fix_chain_curves_list(&on_k, curves(), 1e-6, true).unwrap();
        assert_eq!(on.chain_starts, vec![0, 1]);
        assert_eq!(on.origin, vec![0, 1]);
    }

    #[test]
    fn issue_2009_unevaluable_curves_link_nothing_and_have_no_polar_box() {
        // tangency-labs/smlib 8311f8e: in FixChainCurvesList an end that cannot be
        // evaluated links nothing (upstream links the unset ends, here as duplicates,
        // deleting one); ApproximatePolarBox passes on its evaluations. Both
        // discriminating.
        let empty = || Curve::from(crate::nurbs::b_spline_curve::BSplineCurve::new(3));
        let on = Kernel::default();
        let r_on =
            fix_chain_curves_list(&on, vec![Some(empty()), Some(empty())], 1e-6, true).unwrap();
        assert_eq!((r_on.deleted, r_on.chain_starts.len()), (0, 2));

        let ivl = Extent1d::from_min_max(0.0, 1.0);
        assert!(approximate_polar_box(&on, &empty(), &ivl, 5).is_err());
    }

    #[test]
    fn chain_deletes_duplicates() {
        let curves = vec![
            Some(seg([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])),
            Some(seg([1.0, 0.0, 0.0], [0.0, 0.0, 0.0])),
        ];
        let r = fix_chain_curves_list(&Kernel::default(), curves, 1e-6, true).unwrap();
        assert_eq!(r.deleted, 1);
        assert_eq!(r.origin, vec![0]);
    }

    #[test]
    fn issue_2009_unevaluable_curve_is_not_shown_degenerate_or_closed() {
        // tangency-labs/smlib 8311f8e (SmCurve::IsDegenerate, SmCurve::IsClosed): a
        // curve that cannot be evaluated is shown neither degenerate nor closed;
        // upstream compares the unset points, which coincide.
        let empty = Curve::from(crate::nurbs::b_spline_curve::BSplineCurve::new(3));
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        assert!(empty.evaluate_point(&Kernel::default(), 0.0).is_err());
        let on = Kernel::default();
        // IsDegenerate: upstream would show it degenerate
        assert!(!is_degenerate_base(&on, &empty, 0.0, Some(&ivl)).unwrap());
        // IsClosed: coverage only (the coincident unset points fail the mid test too)
        assert!(!is_closed_base(&on, &empty, &ivl, 0.0).unwrap());
    }

    #[test]
    fn closed_and_degenerate() {
        let k = &Kernel::default();
        let open = seg([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let ivl = open.natural_interval();
        assert!(!open.is_closed(k, &ivl, 0.0).unwrap());
        assert!(!open.is_degenerate(k, EFF_ZERO, None).unwrap());
        let loop_ = hermite([0.0; 3], [1.0, 1.0, 0.0], [0.0; 3], [1.0, -1.0, 0.0]);
        assert!(loop_.is_closed(k, &ivl, 0.0).unwrap());
        let point = hermite([1.0; 3], [0.0; 3], [1.0; 3], [0.0; 3]);
        assert!(point.is_degenerate(k, EFF_ZERO, None).unwrap());
        assert!(is_degenerate_base(k, &open, 0.0, Some(&Extent1d::from_value(0.5))).unwrap());
    }

    #[test]
    fn snap_and_property() {
        let k = &Kernel::default();
        let c = seg([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]);
        assert_eq!(c.snap_to_knots(k, 0.999, 0.01).unwrap(), 1.0);
        assert_eq!(c.snap_to_knots(k, 0.5, 0.01).unwrap(), 0.5);
        let p = [Vec3::new(1.0, 1.0, 0.0)];
        let mut efo = CurvePropertyEfo::new(
            k,
            &c,
            CurvePropertyType::PointInversion,
            None,
            Some(&p),
            0.0,
        );
        let mut out = FunctionValue::default();
        efo.evaluate(0.5, &mut out, true).unwrap();
        assert!((out.f - 1.0).abs() < 1e-12);
        assert!(out.f_prime.abs() < 1e-12);
        let mut none =
            CurvePropertyEfo::new(k, &c, CurvePropertyType::PlaneClassify, None, None, 0.0);
        assert!(none.evaluate(0.5, &mut out, true).is_err());
    }

    #[test]
    fn assert_valid_owner_types() {
        let c = seg([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let mut list = AssertArray::new();
        assert!(c
            .assert_valid(Some(&mut list), false, ObjectKey(1))
            .unwrap());
        assert!(list.is_empty());
        let bad = ObjectRef {
            type_code: super::super::p2::LINE_TYPE,
            key: crate::geom::attribute::ObjectKey(2),
        };
        assert!(!assert_valid_base(
            Some(bad),
            3,
            "SmHermiteCurve",
            Some(&mut list),
            false,
            ObjectKey(1)
        )
        .unwrap());
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn dist_at_and_tangent_equations() {
        let k = &Kernel::default();
        let c = seg([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]);
        let mut e = CpDistAtEnfo::new(k, &c, Vec3::new(1.0, 1.0, 0.0), 1.0, 0.0);
        let mut f = [0.0; 4];
        let mut j = Matrix::new(4, 4);
        e.evaluate(&[0.5, 0.0, 1.0, 0.0], &mut f, Some(&mut j))
            .unwrap();
        assert!(f.iter().all(|v| v.abs() < 1e-12));
        let d = seg([1.0, -1.0, 0.0], [1.0, 1.0, 0.0]);
        let mut f2 = [0.0; 2];
        CcTangentIntEnfo::static_evaluate(k, &c, &d, &[0.5, 0.5], &mut f2, None).unwrap();
        // perpendicular unit tangents: 0 - (-1)
        assert!((f2[0] - 1.0).abs() < 1e-12);
        assert!(f2[1].abs() < 1e-12);
    }

    #[test]
    fn ellipse_sub_interval_degeneracy() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};

        let k = Kernel::default();
        let full = Curve::from(
            Ellipse::new(
                &k,
                Vec3::new(0.0, 0.0, 0.28),
                Vec3::X,
                Vec3::Y,
                Extent1d::from_min_max(0.0, 360.0),
                0.11,
                0.11,
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        let nat = full.natural_interval();
        let tol = 8e-5;
        // Full circle is not degenerate (None or natural interval).
        assert!(!full.is_degenerate(&k, tol, None).unwrap());
        assert!(!full.is_degenerate(&k, tol, Some(&nat)).unwrap());

        // A tiny sub-arc (arc length ~1.1e-5 mm < 8e-5 mm) is degenerate.
        let sliver = Extent1d::from_min_max(nat.min(), nat.evaluate(1.7677e-5));
        assert!(full.is_degenerate(&k, tol, Some(&sliver)).unwrap());

        // The complementary 359.994° arc whose endpoints are 1.1e-5 mm apart is closed, not degenerate.
        let rest = Extent1d::from_min_max(nat.evaluate(1.7677e-5), nat.max());
        assert!(!full.is_degenerate(&k, tol, Some(&rest)).unwrap());

        // A zero-length sub-interval is degenerate.
        let zero = Extent1d::from_value(nat.evaluate(0.25));
        assert!(full.is_degenerate(&k, tol, Some(&zero)).unwrap());

        // A sub-arc of an already-degenerate tiny circle remains degenerate.
        let tiny = Curve::from(
            Ellipse::new(
                &k,
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Extent1d::from_min_max(0.0, 360.0),
                1e-5,
                1e-5,
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        let half =
            Extent1d::from_min_max(tiny.natural_interval().min(), tiny.natural_interval().mid());
        assert!(tiny.is_degenerate(&k, tol, Some(&half)).unwrap());

        // An out-of-domain sub-interval is conservatively not degenerate.
        let outside = Extent1d::from_min_max(nat.max() + 0.1, nat.max() + 0.2);
        assert!(!full.is_degenerate(&k, tol, Some(&outside)).unwrap());

        // An eccentric ellipse near its major-axis apex (short move in Y) vs minor-axis apex
        // (long move in X): the control-polygon enclosure bounds both without sampling.
        let ecc = Curve::from(
            Ellipse::new(
                &k,
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Extent1d::from_min_max(0.0, 360.0),
                100.0,
                1e-4,
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        let ecc_nat = ecc.natural_interval();
        let tiny_flat = Extent1d::from_min_max(ecc_nat.min(), ecc_nat.evaluate(1e-4));
        assert!(ecc.is_degenerate(&k, 1e-4, Some(&tiny_flat)).unwrap());
        let steep = Extent1d::from_min_max(ecc_nat.evaluate(0.25), ecc_nat.evaluate(0.251));
        assert!(!ecc.is_degenerate(&k, 1e-4, Some(&steep)).unwrap());
        let ecc_rest = Extent1d::from_min_max(ecc_nat.evaluate(1e-4), ecc_nat.max());
        assert!(!ecc.is_degenerate(&k, 1e-4, Some(&ecc_rest)).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
