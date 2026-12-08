
    use super::*;
    use crate::curve::curve::{Curve, CurveEvaluate};
    use crate::geom::tol::ZONE_TOL_3D;
    use crate::kernel::Kernel;
    use crate::math::PI;

    #[test]
    fn natural_shapes() {
        let e = Conic::new(ConicType::Ellipse, 2.0, 1.0);
        assert_eq!(e.evaluate_point(0.0), Vec3::new(2.0, 0.0, 0.0));
        assert_eq!(e.evaluate_point(1.0), Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(e.evaluate_point(2.0), Vec3::new(-2.0, 0.0, 0.0));
        let h = Conic::new(ConicType::Hyperbola, 2.0, 1.0);
        assert_eq!(h.evaluate_point(0.0), Vec3::new(2.0, 0.0, 0.0));
        let p = Conic::new(ConicType::Parabola, 1.0, 0.0);
        assert_eq!(p.evaluate_point(2.0), Vec3::new(4.0, 4.0, 0.0));
        let l = Conic::new(ConicType::Line, 0.5, 0.0);
        assert_eq!(l.evaluate_point(3.0), Vec3::new(3.0, 0.5, 0.0));
        assert_eq!(e.dim(), 2);
    }

    #[test]
    fn evaluate_derivatives_and_errors() {
        let e = Conic::new(ConicType::Ellipse, 2.0, 1.0);
        let v = e.evaluate(0.0, 2, true).unwrap();
        assert_eq!(v.len(), 3);
        assert_eq!(v[1], Vec3::new(0.0, 2.0, 0.0));
        let err = e.evaluate(0.0, 3, false).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::TooManyDerivatives { asked: 3, most: 2 })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        let p = e.evaluate(0.3, 0, false).unwrap();
        assert_eq!(p[0], e.evaluate_point(0.3));
    }

    #[test]
    fn implicit_equation_vanishes_on_curve() {
        let mut c = Conic::new(ConicType::Hyperbola, 1.5, 0.7);
        c.transform_2d(0.4, Vec2::new(0.3, -0.2));
        let k = c.compute_implicit_equation();
        for t in [-0.5, 0.0, 0.3, 0.8] {
            let p = c.evaluate_point(t);
            let f = k[0] * p.x * p.x
                + k[1] * p.x * p.y
                + k[2] * p.y * p.y
                + k[3] * p.x
                + k[4] * p.y
                + k[5];
            assert!(f.abs() < 1e-9, "{t}: {f}");
        }
    }

    #[test]
    fn invert_round_trip() {
        let mut c = Conic::new(ConicType::Ellipse, 2.0, 1.0);
        c.transform_2d(30.0 * PI / 180.0, Vec2::new(-0.3, -0.4));
        for t in [-0.7, 0.2, 0.9, 1.5, 2.5] {
            let p = c.evaluate_point(t);
            let u = c.invert_point_on_conic(p).unwrap();
            assert!((u - t).abs() < 1e-9, "{t} -> {u}");
        }
        assert!(c
            .invert_point_on_conic(Vec3::new(10.0, 10.0, 0.0))
            .is_none());
    }

    #[test]
    fn upstream_ellipse_pair_has_four_intersections() {
        // tests/prog_test/src/smCurveTest.cpp: ellipse (2,1) vs ellipse (1,2)
        let a = Conic::new(ConicType::Ellipse, 2.0, 1.0);
        let b = Conic::new(ConicType::Ellipse, 1.0, 2.0);
        let s = a.intersect_conic(&b, ZONE_TOL_3D).unwrap();
        assert_eq!(s.len(), 4);
        let unknown = Conic::empty();
        assert!(unknown.intersect_conic(&b, ZONE_TOL_3D).is_err());
    }

    #[test]
    fn circle_finds_all_four_crossings_with_a_nearly_tangent_ellipse() {
        let circle = Conic::new(ConicType::Ellipse, 1.0, 1.0);
        let (a, b, h) = (0.5, 0.71, 0.49999);
        let mut ellipse = Conic::new(ConicType::Ellipse, a, b);
        ellipse.transform_2d(0.0, Vec2::new(h, 0.0));

        // Substitute y^2 = 1 - x^2 into (x - h)^2/a^2 + y^2/b^2 = 1.
        // Both solutions for x are inside the circle, each with two opposite y values.
        let aa = b * b - a * a;
        let half_b = -h * b * b;
        let cc = b * b * h * h + a * a * (1.0 - b * b);
        let delta = (half_b * half_b - aa * cc).sqrt();
        let hits = circle.intersect_conic(&ellipse, 1e-7).unwrap();
        assert_eq!(hits.len(), 4);
        for x in [(-half_b - delta) / aa, (-half_b + delta) / aa] {
            let y = (1.0 - x * x).sqrt();
            for expected in [Vec3::new(x, y, 0.0), Vec3::new(x, -y, 0.0)] {
                assert!(hits
                    .iter()
                    .any(|hit| circle.evaluate_point(hit.param).distance(expected) < 1e-9));
            }
        }
    }

    #[test]
    fn knots_kind_eq() {
        let c = Conic::new(ConicType::Ellipse, 2.0, 1.0);
        assert_eq!(c.knots(None), (vec![-1.0, 3.0], vec![3, 3]));
        let ivl = Extent1d::from_min_max(0.0, 5.0);
        assert_eq!(c.knots(Some(&ivl)), (vec![3.0], vec![3]));
        assert!(c.is_kind_of(Conic::TYPE));
        assert!(c.is_kind_of(14001));
        assert!(!c.is_kind_of(1));
        let mut d = c;
        assert!(c.approx_eq(&d));
        d.transform_2d(0.1, Vec2::new(0.0, 0.0));
        assert!(!c.approx_eq(&d));
    }

    #[test]
    fn read_ascii_and_binary() {
        let text = "1 SmConic conic type\n2.5 a\n0.5 b\n1 2 origin\n0.25 theta\n";
        let mut db = DatabaseReader::new();
        db.open_for_read(text.as_bytes().to_vec(), FileType::Ascii);
        let c = Conic::read_from_db(&mut db).unwrap();
        assert_eq!(c.conic_type(), ConicType::Hyperbola);
        assert_eq!(c.origin(), Vec2::new(1.0, 2.0));
        assert_eq!(c.sin_cos_theta(), (det::sin(0.25f64), det::cos(0.25f64)));

        let mut bytes = 3u64.to_ne_bytes().to_vec();
        for v in [0.5, 0.0, 0.0, 0.0, 0.0f64] {
            bytes.extend(v.to_ne_bytes());
        }
        let mut db = DatabaseReader::new();
        db.open_for_read(bytes, FileType::Binary);
        let c = Conic::read_from_db(&mut db).unwrap();
        assert_eq!(c.conic_type(), ConicType::Line);
        assert_eq!(c.a(), 0.5);
    }

    #[test]
    fn wr27_zero_and_tiny_tangent_ellipse_uses_computed_second_deriv() {
        // Flat horizontal ellipse (a = 2, b = 0): natural interval [-1, 3], mid = 1.
        // At param = 0 (< mid): pos = (2, 0, 0), tan = (0, 0, 0), sec = (-8, 0, 0).
        let flat = Conic::new(ConicType::Ellipse, 2.0, 0.0);
        let new_len = 1.1 * (EFF_ZERO * (1.0 + 2.0));

        let v_fix = flat.evaluate(0.0, 2, true).unwrap();
        let expected_0 = (new_len / v_fix[2].length()) * v_fix[2];
        assert_eq!(v_fix[0], Vec3::new(2.0, 0.0, 0.0));
        assert_eq!(v_fix[1], expected_0);
        assert!(v_fix[1].x < 0.0 && v_fix[1].y == 0.0 && v_fix[1].z == 0.0);
        assert!((v_fix[1].length() - new_len).abs() <= 1.0e-27);
        assert_eq!(v_fix[2], Vec3::new(-8.0, 0.0, 0.0));
        // Without `non_zero_tangents` the zero tangent stays.
        assert_eq!(flat.evaluate(0.0, 2, false).unwrap()[1], Vec3::ZERO);

        // At param = 2 (> mid = 1): pos = (-2, 0, 0), tan = 0, sec = (+8, 0, 0);
        // entering upper domain half negates the fallback tangent so it points along -X.
        let v_fix_top = flat.evaluate(2.0, 2, true).unwrap();
        let mut expected_2 = (new_len / v_fix_top[2].length()) * v_fix_top[2];
        expected_2 *= -1.0;
        assert_eq!(v_fix_top[0], Vec3::new(-2.0, 0.0, 0.0));
        assert_eq!(v_fix_top[1], expected_2);
        assert!(v_fix_top[1].x < 0.0);
        assert_eq!(v_fix_top[2], Vec3::new(8.0, 0.0, 0.0));

        // Tiny non-zero tangent (|tan| = 2e-15 < new_len = 3.3e-12) also triggers the fallback.
        let tiny = Conic::new(ConicType::Ellipse, 2.0, 1.0e-15);
        let t_fix = tiny.evaluate(0.0, 2, true).unwrap();
        assert_eq!(t_fix[1], expected_0);
        // With non_zero_tangents = false, the exact tangent is preserved.
        let t_exact = tiny.evaluate(0.0, 2, false).unwrap();
        assert_eq!(t_exact[1], Vec3::new(0.0, 2.0e-15, 0.0));

        // Vertical degenerate ellipse (a = 0, b = 3) at -1 (< mid), 1 (== mid), and 3 (> mid).
        let vert = Conic::new(ConicType::Ellipse, 0.0, 3.0);
        let v_len = 1.1 * (EFF_ZERO * (1.0 + 3.0));
        let vm1 = vert.evaluate(-1.0, 2, true).unwrap();
        assert!(vm1[1].y > 0.0 && (vm1[1].length() - v_len).abs() <= 1.0e-27);
        let vp1 = vert.evaluate(1.0, 2, true).unwrap();
        assert!(vp1[1].y < 0.0 && (vp1[1].length() - v_len).abs() <= 1.0e-27);
        let vp3 = vert.evaluate(3.0, 2, true).unwrap();
        assert!(vp3[1].y < 0.0 && (vp3[1].length() - v_len).abs() <= 1.0e-27);
    }

    #[test]
    fn wr27_hyperbola_transformed_conic_and_curve_dispatch() {
        let k = Kernel::default();

        // Degenerate hyperbola (a = 2, b = 0), natural interval mid = 0.
        let hyp = Conic::new(ConicType::Hyperbola, 2.0, 0.0);
        let h_len = 1.1 * (EFF_ZERO * (1.0 + 2.0));
        let h0 = hyp.evaluate(0.0, 2, true).unwrap();
        assert!(h0[1].x > 0.0 && (h0[1].length() - h_len).abs() <= 1.0e-27);

        // Above mid (param = 1e-15 > 0): |tan| = 8e-15 < 3.3e-12, negated to -X.
        let hp = hyp.evaluate(1.0e-15, 2, true).unwrap();
        assert!(hp[1].x < 0.0);

        // Rotated & translated degenerate ellipse dispatched via Curve and CurveEvaluate.
        let mut rot = Conic::new(ConicType::Ellipse, 2.0, 0.0);
        rot.transform_2d(PI / 3.0, Vec2::new(10.0, -4.0));
        let crv = Curve::from(rot);
        let pos = rot.evaluate_point(0.0);
        let r_len = 1.1 * (EFF_ZERO * (1.0 + pos.max_dimension()));

        let c_fix = crv.evaluate(&k, 0.0, 2, false, true).unwrap();
        let direct = rot.evaluate(0.0, 2, true).unwrap();
        let via_trait = CurveEvaluate::evaluate(&rot, &k, 0.0, 2, true, true).unwrap();
        assert_eq!(c_fix, direct);
        assert_eq!(via_trait, direct);
        assert!((c_fix[1].length() - r_len).abs() <= 1.0e-25);
        assert!(c_fix[1].dot(c_fix[2]) > 0.0);

        let mut buf = [Vec3::new(99.0, -77.0, 55.0); 3];
        crv.evaluate_into(&k, 0.0, false, true, &mut buf).unwrap();
        assert_eq!(buf.as_slice(), c_fix.as_slice());

        // Totally collapsed conic (sec == 0): len > new_len is false (no NaN).
        let zero_conic = Conic::new(ConicType::Ellipse, 0.0, 0.0);
        assert_eq!(zero_conic.evaluate(0.0, 2, true).unwrap()[1], Vec3::ZERO);
    }

    #[test]
    fn wr27_other_deriv_orders_unchanged() {
        let degen = Conic::new(ConicType::Ellipse, 2.0, 0.0);
        for param in [0.0, 2.0] {
            for d in [0, 1] {
                assert_eq!(degen.evaluate(param, d, true).unwrap().len(), d + 1);
            }
            assert!(degen.evaluate(param, 3, true).is_err());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
