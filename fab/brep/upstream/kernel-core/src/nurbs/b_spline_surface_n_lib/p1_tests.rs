
    use super::*;
    use crate::error::nurbs::NurbsFailure;
    use crate::error::SM_ERR_NULL_POINTER;
    use crate::nurbs::math::NOW;

    fn plane_surface() -> BSplineSurface {
        let net = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| CPoint::new(f64::from(i), f64::from(j), 0.1 * f64::from(i * j), NOW))
                    .collect()
            })
            .collect();
        let sur = Surface::new(
            net,
            2,
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        BSplineSurface::from_nurb(sur, false)
    }

    /// A bicubic Coons patch given no derivative curves names them as missing: the
    /// caller's input, status `SM_ERR`. The bilinear patch of the same sides needs none.
    #[test]
    fn a_bicubic_coons_patch_without_derivative_curves_names_them() {
        let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
        let line = |a, b| BSplineCurve::create_line_segment(3, a, b).unwrap();
        let sides = || {
            [
                line(p(0.0, 0.0), p(0.0, 1.0)),
                line(p(1.0, 0.0), p(1.0, 1.0)),
                line(p(0.0, 0.0), p(1.0, 0.0)),
                line(p(0.0, 1.0), p(1.0, 1.0)),
            ]
        };
        let e = BSplineSurface::create_coons_patch(1e-6, false, &mut sides(), &mut []).unwrap_err();
        assert_eq!(
            e.nurbs_failure(),
            Some(&NurbsFailure::BSpline(
                BSplineFailure::DerivativeCurvesMissing
            )),
            "{e:?}"
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert!(BSplineSurface::create_coons_patch(1e-6, true, &mut sides(), &mut []).is_ok());
    }

    /// A cubic Bezier curve on [0, 1] through the four control points.
    fn bezier(p: [(f64, f64, f64); 4]) -> Curve {
        let pw = p
            .iter()
            .map(|&(x, y, z)| CPoint::new(x, y, z, NOW))
            .collect();
        Curve::new(pw, 3, bezier_knots()).unwrap()
    }

    /// WR-613 (the fork's tangency-labs/smlib@7fd9fb0): the unit square in z = 0 whose
    /// left and right sides lie on the plane (cross derivative (1, 0, 0), no twist) and
    /// whose bottom and top sides are a blend's, its cross derivative `(0, 1, u (1 - u))`
    /// turning out of the plane (twist (0, 0, 1) at u = 0). The mean twist leaves the
    /// patch's u derivative along the plane's sides off their cross derivative by up to
    /// 0.048 out of the plane; with the plane's sides marked the corners take the
    /// blend's twist and the patch meets the plane's cross derivative along them.
    #[test]
    fn wr_613_face_sides_meet_their_cross_derivative() {
        let third = 1.0 / 3.0;
        let along = |x: f64, y: f64, d: (f64, f64)| {
            bezier([
                (x, y, 0.0),
                (x + d.0 * third, y + d.1 * third, 0.0),
                (x + d.0 * 2.0 * third, y + d.1 * 2.0 * third, 0.0),
                (x + d.0, y + d.1, 0.0),
            ])
        };
        let across_plane = || bezier([(1.0, 0.0, 0.0); 4]);
        let across_blend = || {
            bezier([
                (0.0, 1.0, 0.0),
                (0.0, 1.0, third),
                (0.0, 1.0, third),
                (0.0, 1.0, 0.0),
            ])
        };
        // the worst miss of the patch's u derivative along its left and right sides
        let miss = |face_sides: u32| -> f64 {
            let mut lr = [
                along(0.0, 0.0, (0.0, 1.0)),
                along(1.0, 0.0, (0.0, 1.0)),
                across_plane(),
                across_plane(),
            ];
            let mut bt = [
                along(0.0, 0.0, (1.0, 0.0)),
                along(0.0, 1.0, (1.0, 0.0)),
                across_blend(),
                across_blend(),
            ];
            let (sur, _) = create_coons_srf(1e-6, &mut lr, &mut bt, face_sides).unwrap();
            let sur = BSplineSurface::from_nurb(sur, false);
            let mut worst: f64 = 0.0;
            for (u, der) in [(0.0, &lr[2]), (1.0, &lr[3])] {
                for i in 0..=20 {
                    let v = f64::from(i) / 20.0;
                    let d = sur
                        .evaluate_simple(Point2::new(u, v), 1, 0, u > 0.5, true, false)
                        .unwrap();
                    let want = der.derivs(v, Side::Left, 1).unwrap()[0];
                    worst = worst.max((d[1][0] - want).length());
                }
            }
            worst
        };
        let mean = miss(0);
        assert!(mean > 0.04, "the mean twist misses by {mean}");
        let faces = miss(COONS_FACE_LEFT | COONS_FACE_RIGHT);
        assert!(faces < 1e-12, "the face sides miss by {faces}");
        // marking the blend's sides instead does not help the plane's
        let blend = miss(COONS_FACE_BOTTOM | COONS_FACE_TOP);
        assert!(blend > 0.04, "{blend}");
    }

    #[test]
    fn make_knots_greville() {
        let u = [0.0, 0.1, 0.5, 0.6, 1.0];
        let mut k = [0.0; 9];
        make_knots(&u, 4, 3, &mut k).unwrap();
        assert_eq!(k[0], 0.0);
        assert_eq!(k[8], 1.0);
        // (0.1 + 0.5 + 0.6) / 3 = 0.4 -> snapped to 0.5 (forward < size / 3)
        assert_eq!(k[4], 0.5);
        assert!(make_knots(&u, 4, 0, &mut k).is_err());
    }

    #[test]
    fn trim_boundaries() {
        let knots = [0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0];
        let dom = Extent2d::from_bounds(0.3, 0.0, 0.6, 1.0);
        let (a, b) =
            check_trim_boundaries(&knots, 0.4, Some(3), 0.55, Some(3), &dom, SurfParamType::U)
                .unwrap();
        assert_eq!((a, b), (0.25, 0.75));
        assert!(
            check_trim_boundaries(&knots, 0.4, Some(9), 0.55, None, &dom, SurfParamType::U)
                .is_err()
        );
    }

    #[test]
    fn zero_derivs() {
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut su = Vec3::new(0.0, 0.0, 0.0);
        let mut sv = Vec3::new(0.0, 1.0, 0.0);
        let ok = check_zero_surface_derivs(
            Point2::new(0.2, 0.9),
            &dom,
            &mut su,
            &mut sv,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            1.0e-6,
        );
        assert!(ok);
        assert!(su.x < 0.0); // flipped: v above the middle
    }

    #[test]
    fn evaluate_and_reverse() {
        let mut s = plane_surface();
        let p = s.evaluate_point(Point2::new(0.25, 0.5)).unwrap();
        let d = s
            .evaluate_simple(Point2::new(0.25, 0.5), 1, 1, true, true, false)
            .unwrap();
        assert_eq!(d[0][0], p);
        s.reverse(SurfParamType::U).unwrap();
        let q = s.evaluate_point(Point2::new(0.75, 0.5)).unwrap();
        assert!((p - q).length() < 1e-12);
        s.reparameterize(&Extent2d::from_bounds(0.0, 0.0, 2.0, 2.0))
            .unwrap();
        assert_eq!(s.natural_uv_domain().max().x, 2.0);
    }

    #[test]
    fn missing_nurb() {
        let s = BSplineSurface::new();
        assert!(matches!(
            s.approximate_offset_surface(0.1, 0.01, OffsetParamType::Inherited),
            Err(e) if e.sm_status() == Some(SM_ERR_NULL_POINTER)
                && e.nurbs_failure()
                    == Some(&NurbsFailure::BSpline(BSplineFailure::NoNurbsForm))
        ));
    }

    #[test]
    fn make_knots_absurd_sizes_are_errors() {
        // fuzz regression: n + p + 2 overflowed
        let u = [0.0, 0.5, 1.0];
        let mut k = [0.0; 6];
        assert!(make_knots(&u, 2, usize::MAX, &mut k).is_err());
        assert!(make_knots(&u, 2, 1, &mut k).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
