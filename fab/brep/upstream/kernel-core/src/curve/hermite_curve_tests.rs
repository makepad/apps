
    #[test]
    fn cubic_chord_bound_covers_closed_and_overshooting_control_hulls() {
        let p = |x, y, z| Point3::new(x, y, z);
        assert_eq!(
            cubic_chord_bound([p(0., 0., 0.), p(1., 2., 0.), p(2., -1., 0.), p(3., 0., 0.)]),
            2.
        );
        assert_eq!(
            cubic_chord_bound([p(0., 0., 0.), p(-2., 0., 0.), p(4., 0., 0.), p(3., 0., 0.)]),
            2.
        );
        assert_eq!(
            cubic_chord_bound([p(0., 0., 0.), p(0., 3., 0.), p(0., 0., 4.), p(0., 0., 0.)]),
            4.
        );
        assert_eq!(cubic_chord_bound([p(1., 2., 3.); 4]), 0.);
    }

    #[test]
    fn hermite_trait_rejects_order_above_evaluation_bound() {
        use crate::curve::curve::p2::CurveEvaluate;
        let h = HermiteCurve::new(Vec3::ZERO, Vec3::X, Vec3::X, Vec3::X, 3);
        let result = CurveEvaluate::evaluate(&h, &Kernel::default(), 0.5, 65, false, false);
        assert!(matches!(
            result,
            Err(crate::error::SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn hermite_direct_bound_and_values() {
        use crate::error::SolidError;
        let k = Kernel::default();
        for tangent in [Vec3::X, Vec3::ZERO] {
            let h = HermiteCurve::new(Vec3::ZERO, tangent, Vec3::new(2.0, 3.0, 4.0), Vec3::X, 3);
            for nonzero in [false, true] {
                let full = h.evaluate(0.0, 64, nonzero).unwrap();
                assert_eq!(full.len(), 65);
                assert!(full[4..].iter().all(|v| *v == Vec3::ZERO));
                for n in [0, 1, 2, 3, 5] {
                    let values = h.evaluate(0.0, n, nonzero).unwrap();
                    for (a, b) in values.iter().zip(&full) {
                        assert_eq!(
                            (a.x.to_bits(), a.y.to_bits(), a.z.to_bits()),
                            (b.x.to_bits(), b.y.to_bits(), b.z.to_bits())
                        );
                    }
                }
                for n in [65, usize::MAX] {
                    assert!(matches!(
                        h.evaluate(0.0, n, nonzero),
                        Err(SolidError::InvalidInput { .. })
                    ));
                    assert!(matches!(
                        Curve::from(h).evaluate(&k, 0.0, n, false, nonzero),
                        Err(SolidError::InvalidInput {
                            operation: "curve::curve::p2::Curve::evaluate",
                            ..
                        })
                    ));
                }
            }
        }
    }
    use super::*;
    use crate::curve::curve::Curve;
    use crate::kernel::Kernel;

    fn sample() -> HermiteCurve {
        HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::new(3.0, 3.0, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
            3,
        )
    }

    #[test]
    fn write_then_read_round_trips() {
        let h = sample();
        for ft in [FileType::Ascii, FileType::Binary] {
            let mut w = DatabaseWriter::open_for_write(ft);
            h.write_to_db(&mut w, 30).unwrap();
            let bytes = w.into_bytes();
            if ft == FileType::Ascii {
                let text = String::from_utf8(bytes.clone()).unwrap();
                assert_eq!(text.lines().count(), 6);
                assert!(text.starts_with(
                    "0.0000000000000000 0.0000000000000000 0.0000000000000000 SmHermiteCurve Initial point        \n"
                ));
            } else {
                assert_eq!(bytes.len(), 18 * 8);
            }
            let mut r = DatabaseReader::new();
            r.open_for_read(bytes, ft);
            let back = HermiteCurve::read_from_db(&mut r).unwrap();
            assert_eq!(back.start_point(), h.start_point());
            assert_eq!(back.end_derivative(), h.end_derivative());
            assert_eq!(back.power_basis(), h.power_basis());
        }
    }

    #[test]
    fn interpolates_ends() {
        let h = sample();
        assert_eq!(h.evaluate_point(0.0), h.start_point());
        assert_eq!(h.evaluate_point(1.0), h.end_point());
        let e = h.evaluate(1.0, 1, false).unwrap();
        assert_eq!(e[1], h.end_derivative());
        let e = h.evaluate(0.0, 5, false).unwrap();
        assert_eq!(e.len(), 6);
        assert_eq!(e[1], h.start_derivative());
        assert_eq!(e[4], Vec3::ZERO);
        assert_eq!(e[5], Vec3::ZERO);
    }

    #[test]
    fn bezier_and_bbox() {
        let h = sample();
        let b = h.bezier_points();
        assert_eq!(b[1], Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(b[2], Vec3::new(3.0, 2.0, 0.0));
        let mut e = Extent3d::new();
        h.calculate_bounding_box(Some(&mut e), None, None).unwrap();
        assert_eq!(e.min(), Vec3::ZERO);
        assert_eq!(e.max(), Vec3::new(3.0, 3.0, 0.0));
    }

    #[test]
    fn overflowing_chord_keeps_the_pseudo_box_basis() {
        // fuzz: a control point at `-1e300` overflows the chord's squared length;
        // upstream ignores the `MakeUnitOrthoVectors` failure (its `SetBasis` then
        // fails on a zero third axis) and the box keeps its basis
        let h = HermiteCurve::new(
            Vec3::new(0.0, 0.0, -1e300),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1e300),
            Vec3::new(1.0, 0.0, 0.0),
            3,
        );
        let mut pb = PseudoBox::new();
        let before = pb;
        h.calculate_bounding_box(None, Some(&mut pb), None).unwrap();
        assert_eq!(pb.basis(), before.basis());
    }

    #[test]
    fn zero_tangent_is_fixed() {
        // D1 = 0: the tangent at 0 is replaced by a tiny vector along H''(0).
        let h = HermiteCurve::new(Vec3::ZERO, Vec3::ZERO, Vec3::X, Vec3::X, 3);
        let e = h.evaluate(0.0, 1, true).unwrap();
        assert!(e[1].length() > 0.0 && e[1].x > 0.0);
        assert_eq!(h.evaluate(0.0, 1, false).unwrap()[1], Vec3::ZERO);
    }

    #[test]
    fn knots_and_kind() {
        let h = sample();
        assert_eq!(h.knots(None), (vec![0.0, 1.0], vec![3, 3]));
        let ivl = Extent1d::from_min_max(0.5, 2.0);
        assert_eq!(h.knots(Some(&ivl)), (vec![1.0], vec![3]));
        assert!(h.is_kind_of(HermiteCurve::TYPE).unwrap());
        assert!(!h.is_kind_of(1).unwrap());
        assert!(h.is_kind_of(14001).unwrap());
        assert!(h.approx_eq(&sample()));
        assert!(!h.approx_eq(&HermiteCurve::empty(3)));
    }

    #[test]
    fn chord_height_of_closed_curve_is_polygon_length() {
        let h = HermiteCurve::new(
            Vec3::ZERO,
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::ZERO,
            Vec3::new(0.0, -3.0, 0.0),
            3,
        );
        let expected = 1.0 + 2f64.sqrt() + 1.0;
        assert!((h.chord_height() - expected).abs() < 1e-15);
    }

    #[test]
    fn read_ascii() {
        let text = "1 2 3 a\n4 5 6\n7 8 9\n1 1 1\n2 2 2\n3 3 3\n";
        let mut db = DatabaseReader::new();
        db.open_for_read(text.as_bytes().to_vec(), FileType::Ascii);
        let h = HermiteCurve::read_from_db(&mut db).unwrap();
        assert_eq!(h.start_point(), Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(h.power_basis().1, Vec3::new(3.0, 3.0, 3.0));
        assert_eq!(h.dim(), 3);
    }

    #[test]
    fn wr26_evaluate_zeroes_all_higher_derivative_slots_including_last() {
        let p1 = Vec3::new(1.0, -2.0, 0.5);
        let d1 = Vec3::new(2.5, 1.0, -3.0);
        let p2 = Vec3::new(-1.5, 4.0, 2.0);
        let d2 = Vec3::new(-0.5, 3.0, 1.25);
        let h = HermiteCurve::new(p1, d1, p2, d2, 3);
        let (c, d) = h.power_basis();
        assert!(c.x != 0.0 && c.y != 0.0 && c.z != 0.0);
        assert!(d.x != 0.0 && d.y != 0.0 && d.z != 0.0);

        for u in [0.0, 0.35, 0.7, 1.0] {
            let expected_0 = p1 + u * (d1 + u * (c + u * d));
            let expected_1 = d1 + u * (2.0 * c + 3.0 * u * d);
            let expected_2 = 2.0 * c + 6.0 * u * d;
            let expected_3 = 6.0 * d;

            for num_derivs in [4, 5, 6, 10] {
                for non_zero_tangents in [false, true] {
                    let out = h.evaluate(u, num_derivs, non_zero_tangents).unwrap();
                    assert_eq!(out.len(), num_derivs + 1);
                    assert_eq!(out[0], expected_0);
                    assert_eq!(out[1], expected_1);
                    assert_eq!(out[2], expected_2);
                    assert_eq!(out[3], expected_3);
                    assert_eq!(out[num_derivs], Vec3::ZERO);
                    for (k, &deriv) in out.iter().enumerate().skip(4) {
                        assert_eq!(deriv, Vec3::ZERO, "non-zero derivative at order {k}");
                    }
                }
            }
        }

        // Zero start tangent at u = 0 with non_zero_tangents = true exercises the
        // second-derivative fallback branch while still zero-filling orders 4..=num_derivs.
        let h_zero_start = HermiteCurve::new(p1, Vec3::ZERO, p2, d2, 3);
        let (c0, d0) = h_zero_start.power_basis();
        let scaled_zero = EFF_ZERO * (1.0 + p1.max_dimension());
        let new_len = 1.1 * scaled_zero;
        let second = 2.0 * c0;
        let expected_fixed_d1 = (new_len / second.length()) * second;
        for num_derivs in [4, 5, 6, 10] {
            let out = h_zero_start.evaluate(0.0, num_derivs, true).unwrap();
            assert_eq!(out.len(), num_derivs + 1);
            assert_eq!(out[0], p1);
            assert_eq!(out[1], expected_fixed_d1);
            assert!(out[1].length() > 0.0);
            assert_eq!(out[2], second);
            assert_eq!(out[3], 6.0 * d0);
            assert_eq!(out[num_derivs], Vec3::ZERO);
            for (k, &deriv) in out.iter().enumerate().skip(4) {
                assert_eq!(deriv, Vec3::ZERO, "non-zero derivative at order {k}");
            }
        }
    }

    #[test]
    fn wr26_curve_dispatch_preserves_zero_last_slot() {
        let h = HermiteCurve::new(
            Vec3::new(1.0, -2.0, 0.5),
            Vec3::new(2.5, 1.0, -3.0),
            Vec3::new(-1.5, 4.0, 2.0),
            Vec3::new(-0.5, 3.0, 1.25),
            3,
        );
        let curve = Curve::from(h);
        let k = Kernel::default();
        let out = curve.evaluate(&k, 0.4, 5, true, false).unwrap();
        assert_eq!(out.len(), 6);
        assert_eq!(&out[..4], h.evaluate(0.4, 3, false).unwrap().as_slice());
        assert_eq!(out[4], Vec3::ZERO);
        assert_eq!(out[5], Vec3::ZERO);

        let mut buf = [Vec3::UNDEF; 6];
        curve.evaluate_into(&k, 0.4, true, false, &mut buf).unwrap();
        assert_eq!(buf.as_slice(), out.as_slice());
        assert_eq!(buf[4], Vec3::ZERO);
        assert_eq!(buf[5], Vec3::ZERO);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
