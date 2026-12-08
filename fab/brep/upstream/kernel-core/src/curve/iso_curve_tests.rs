
    use super::*;
    use crate::nurbs::math::CPoint;
    use crate::nurbs::srf_basic::Surface;

    /// A bilinear patch over `[0, 2] x [-1, 3]`.
    fn patch() -> BSplineSurface {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, 1.0),
                CPoint::new(0.0, 1.0, 0.0, 1.0),
            ],
            vec![
                CPoint::new(1.0, 0.0, 1.0, 1.0),
                CPoint::new(1.0, 1.0, 2.0, 1.0),
            ],
        ];
        let s = Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 2.0, 2.0],
            vec![-1.0, -1.0, 3.0, 3.0],
        )
        .expect("surface");
        BSplineSurface::from_nurb(s, false)
    }

    /// The same bilinear net as [`patch`] over `[u_min, u_min + 2] x [v_min, v_min + 4]`.
    fn patch_with_domain(u_min: f64, v_min: f64) -> BSplineSurface {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, 1.0),
                CPoint::new(0.0, 1.0, 0.0, 1.0),
            ],
            vec![
                CPoint::new(1.0, 0.0, 1.0, 1.0),
                CPoint::new(1.0, 1.0, 2.0, 1.0),
            ],
        ];
        let s = Surface::new(
            net,
            1,
            1,
            vec![u_min, u_min, u_min + 2.0, u_min + 2.0],
            vec![v_min, v_min, v_min + 4.0, v_min + 4.0],
        )
        .expect("surface");
        BSplineSurface::from_nurb(s, false)
    }

    /// The same bilinear net as [`patch`] over `[0, 2] x [0, 2]` (equal u and v
    /// intervals, zero minima: the ordinary success control).
    fn equal_domain_patch() -> BSplineSurface {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, 1.0),
                CPoint::new(0.0, 1.0, 0.0, 1.0),
            ],
            vec![
                CPoint::new(1.0, 0.0, 1.0, 1.0),
                CPoint::new(1.0, 1.0, 2.0, 1.0),
            ],
        ];
        let s = Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 2.0, 2.0],
            vec![0.0, 0.0, 2.0, 2.0],
        )
        .expect("surface");
        BSplineSurface::from_nurb(s, false)
    }

    fn assert_point(actual: Point3, expected: Point3) {
        let d = actual.distance(expected);
        assert!(d < 1e-12, "point {actual:?} != {expected:?} (distance {d})");
    }

    /// Checks a UV line against its independent UV map (`uv_of`), its lift
    /// through the iso curve's own surface accessor and the same iso curve evaluated
    /// at the same parameter, and an independent bilinear formula (`lift_of`).
    fn assert_uv_line(
        line: &Curve,
        k: &Kernel,
        iso: &IsoCurve,
        samples: &[f64],
        uv_of: impl Fn(f64) -> Point3,
        lift_of: impl Fn(f64) -> Point3,
    ) {
        assert_eq!(line.dim(), 2);
        assert_eq!(line.natural_interval(), iso.natural_interval());
        for &t in samples {
            let p = line.evaluate_point(k, t).expect("uv line point");
            assert_point(p, uv_of(t));
            let lifted = iso
                .surface()
                .evaluate_point(k, Point2::new(p.x, p.y))
                .expect("lifted surface point");
            assert_point(lifted, iso.evaluate_point(k, t).expect("iso point"));
            assert_point(lifted, lift_of(t));
        }
    }

    #[test]
    fn clamps_to_domain() {
        let c = IsoCurve::new(patch(), SurfParamType::U, 5.0, true, true);
        assert_eq!(c.iso_parameter(), 2.0);
        let c = IsoCurve::new(patch(), SurfParamType::V, -5.0, true, true);
        assert_eq!(c.iso_parameter(), -1.0);
        let c = IsoCurve::new(patch(), SurfParamType::V, -5.0, true, false);
        assert_eq!(c.iso_parameter(), -5.0);
    }

    #[test]
    fn interval_and_knots() {
        let c = IsoCurve::new(patch(), SurfParamType::U, 1.0, false, true);
        let i = c.natural_interval();
        assert_eq!((i.min(), i.max()), (-1.0, 3.0));
        let (k, m) = c.knots(None).expect("knots");
        assert_eq!(k, vec![-1.0, 3.0]);
        assert_eq!(m, vec![2, 2]);
        let c = IsoCurve::new(patch(), SurfParamType::V, 1.0, false, true);
        let i = c.natural_interval();
        assert_eq!((i.min(), i.max()), (0.0, 2.0));
    }

    #[test]
    fn equality_and_types() {
        let k = &Kernel::default();
        let a = IsoCurve::new(patch(), SurfParamType::U, 1.0, false, true);
        let b = IsoCurve::new(patch(), SurfParamType::U, 1.0 + 1e-15, false, true);
        assert!(a.approx_eq(k, &b).unwrap());
        let c = IsoCurve::new(patch(), SurfParamType::U, 1.0, true, true);
        assert!(!a.approx_eq(k, &c).unwrap());
        assert!(IsoCurve::is_kind_of(IsoCurve::TYPE));
        assert!(IsoCurve::is_kind_of(curve_base::TYPE));
        assert_eq!(a.type_string(), "SmIsoCurve_TYPE");
    }

    #[test]
    fn evaluation_and_errors() {
        let k = &Kernel::default();
        let a = IsoCurve::new(patch(), SurfParamType::V, 1.0, false, true);
        // constant v = 1 on the patch: x = u / 2, y = (v + 1) / 4
        let p = a.evaluate_point(k, 0.5).expect("point");
        assert!((p.y - 0.5).abs() < 1e-12);
        let d = a.evaluate(k, 0.5, 1, false, true).expect("evaluate");
        assert_eq!(d.len(), 2);
        assert!(d[0].distance(p) < 1e-12);
        assert!((d[1].x - 0.5).abs() < 1e-12 && d[1].y.abs() < 1e-12);
    }

    #[test]
    fn uv_iso_line_uses_each_varying_interval_and_origin() {
        let k = &Kernel::default();
        let iso = 1.0;

        // Constant u: UV(t) = (iso, t, 0) over the v interval.
        let u = IsoCurve::new(patch(), SurfParamType::U, iso, false, true);
        let line = u.create_uv_iso_line_with_nurb(k).expect("U line");
        assert_uv_line(
            &line,
            k,
            &u,
            &[-1.0, 0.5, 3.0],
            |t| Point3::new(iso, t, 0.0),
            // Bilinear patch: x = u/2, y = (v + 1)/4, z = u (v + 5)/8.
            |t| Point3::new(iso / 2.0, (t + 1.0) / 4.0, iso * (t + 5.0) / 8.0),
        );

        // Constant v: UV(t) = (t, iso, 0) over the u interval.
        let v = IsoCurve::new(patch(), SurfParamType::V, iso, false, true);
        let line = v.create_uv_iso_line_with_nurb(k).expect("V line");
        assert_uv_line(
            &line,
            k,
            &v,
            &[0.0, 0.5, 2.0],
            |t| Point3::new(t, iso, 0.0),
            |t| Point3::new(t / 2.0, (iso + 1.0) / 4.0, t * (iso + 5.0) / 8.0),
        );
    }

    #[test]
    fn uv_iso_line_equal_domain_control() {
        let k = &Kernel::default();
        let iso = 1.0;
        let u = IsoCurve::new(equal_domain_patch(), SurfParamType::U, iso, false, true);
        let on = u.create_uv_iso_line_with_nurb(k).expect("U line");
        assert_uv_line(
            &on,
            k,
            &u,
            &[0.0, 0.5, 2.0],
            |t| Point3::new(iso, t, 0.0),
            // x = u/2, y = v/2, z = u (v + 2)/4.
            |t| Point3::new(iso / 2.0, t / 2.0, iso * (t + 2.0) / 4.0),
        );
        let v = IsoCurve::new(equal_domain_patch(), SurfParamType::V, iso, false, true);
        let line = v.create_uv_iso_line_with_nurb(k).expect("V line");
        assert_uv_line(
            &line,
            k,
            &v,
            &[0.0, 0.5, 2.0],
            |t| Point3::new(t, iso, 0.0),
            |t| Point3::new(t / 2.0, iso / 2.0, t * (iso + 2.0) / 4.0),
        );
    }

    #[test]
    fn uv_iso_line_opt_in_translated_domain_origin() {
        let k = &Kernel::default();
        let (u_min, v_min) = (1.0, 2.0);
        let (iso_u, iso_v) = (1.5, 3.0);
        let patch = || patch_with_domain(u_min, v_min);

        // Constant u over the translated v interval: the varying origin is zero, not
        // the domain minimum (which P + s*V would add to every returned UV).
        let u = IsoCurve::new(patch(), SurfParamType::U, iso_u, false, true);
        let line = u.create_uv_iso_line_with_nurb(k).expect("U line");
        assert_uv_line(
            &line,
            k,
            &u,
            &[v_min, 4.0, v_min + 4.0],
            |t| Point3::new(iso_u, t, 0.0),
            |t| {
                let lu = iso_u - u_min;
                let lv = t - v_min;
                Point3::new(lu / 2.0, lv / 4.0, (lu / 2.0) * (1.0 + lv / 4.0))
            },
        );

        // Constant v over the translated u interval, likewise from a zero origin.
        let v = IsoCurve::new(patch(), SurfParamType::V, iso_v, false, true);
        let line = v.create_uv_iso_line_with_nurb(k).expect("V line");
        assert_uv_line(
            &line,
            k,
            &v,
            &[u_min, 2.0, u_min + 2.0],
            |t| Point3::new(t, iso_v, 0.0),
            |t| {
                let lu = t - u_min;
                let lv = iso_v - v_min;
                Point3::new(lu / 2.0, lv / 4.0, (lu / 2.0) * (1.0 + lv / 4.0))
            },
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
