
    use super::*;
    use crate::nurbs::crv_basic::Curve as NurbCurve;

    #[test]
    fn bspline_centroid_enclosure_encloses_cubic_with_zero_start_derivative() {
        // Planar cubic (0,0,0), (0,0,0), (1,1,0), (2,0,0): zero derivative at t = 0 keeps the
        // tangent cone open at the start, so the control-hull + hodograph bound must enclose it.
        let k = Kernel::default();
        let nurb = NurbCurve::new(
            vec![
                CPoint::from_point(Vec3::new(0.0, 0.0, 0.0)),
                CPoint::from_point(Vec3::new(0.0, 0.0, 0.0)),
                CPoint::from_point(Vec3::new(1.0, 1.0, 0.0)),
                CPoint::from_point(Vec3::new(2.0, 0.0, 0.0)),
            ],
            3,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let curve = BSplineCurve::from_nurb(nurb, 3, false);
        let [bx, by, bz] = bspline_centroid_enclosure(&k, &curve, 1e-7)
            .unwrap()
            .world_box()
            .unwrap();

        // Exact closed form via u = 10t - 8, |C'(t)| = 3t sqrt(10t^2 - 16t + 8), a = 4:
        // antiderivatives of u^k sqrt(u^2 + a^2) over [-8, 2].
        let a = 4.0_f64;
        let a2 = a * a;
        let a4 = a2 * a2;
        let a6 = a4 * a2;
        let i0 = |u: f64| {
            let r = (u * u + a2).sqrt();
            0.5 * (u * r + a2 * det::asinh(u / a))
        };
        let i1 = |u: f64| {
            let s = u * u + a2;
            s * s.sqrt() / 3.0
        };
        let i2 = |u: f64| {
            let r = (u * u + a2).sqrt();
            (u * (2.0 * u * u + a2) * r - a4 * det::asinh(u / a)) / 8.0
        };
        let i3 = |u: f64| {
            let s = u * u + a2;
            let r = s.sqrt();
            s * s * r / 5.0 - a2 * s * r / 3.0
        };
        let i4 = |u: f64| {
            let u2 = u * u;
            let r = (u2 + a2).sqrt();
            (u * (8.0 * u2 * u2 + 2.0 * a2 * u2 - 3.0 * a4) * r + 3.0 * a6 * det::asinh(u / a))
                / 48.0
        };
        let eval = |c: [f64; 5]| {
            c[0] * (i0(2.0) - i0(-8.0))
                + c[1] * (i1(2.0) - i1(-8.0))
                + c[2] * (i2(2.0) - i2(-8.0))
                + c[3] * (i3(2.0) - i3(-8.0))
                + c[4] * (i4(2.0) - i4(-8.0))
        };
        let l_raw = eval([8.0, 1.0, 0.0, 0.0, 0.0]);
        let exact_x = eval([11264.0, 3712.0, 336.0, -2.0, -1.0]) / (1000.0 * l_raw);
        let exact_y = 3.0 * eval([1024.0, -128.0, -144.0, -22.0, -1.0]) / (1000.0 * l_raw);

        assert!(
            bx.lo <= exact_x && exact_x <= bx.hi,
            "x box [{}, {}] must contain exact {exact_x}",
            bx.lo,
            bx.hi
        );
        assert!(
            by.lo <= exact_y && exact_y <= by.hi,
            "y box [{}, {}] must contain exact {exact_y}",
            by.lo,
            by.hi
        );
        assert!(
            bz.lo <= 0.0 && 0.0 <= bz.hi,
            "z box [{}, {}] must contain 0.0",
            bz.lo,
            bz.hi
        );
        assert!(bx.hi - bx.lo <= 2e-7, "x width {}", bx.hi - bx.lo);
        assert!(by.hi - by.lo <= 2e-7, "y width {}", by.hi - by.lo);
        assert!(bz.hi - bz.lo <= 2e-7, "z width {}", bz.hi - bz.lo);
    }

    #[test]
    fn bspline_centroid_enclosure_caps_initial_spans_before_queue() {
        let k = Kernel::default();
        // A linear spline with MAX_PIECES + 1 nonempty spans must be refused before building
        // spans or the refinement queue.
        let n_spans = MAX_PIECES + 1;
        let cpts: Vec<CPoint> = (0..=n_spans)
            .map(|i| CPoint::from_point(Vec3::new(i as f64, (i % 2) as f64, 0.0)))
            .collect();
        let mut knots = Vec::with_capacity(n_spans + 3);
        knots.push(0.0);
        for i in 0..=n_spans {
            knots.push(i as f64);
        }
        knots.push(n_spans as f64);
        let nurb = NurbCurve::new(cpts, 1, knots).unwrap();
        let curve = BSplineCurve::from_nurb(nurb, 3, false);
        let err = bspline_centroid_enclosure(&k, &curve, 1e-4).unwrap_err();
        assert!(
            matches!(
                err,
                SolidError::Failed(ref f)
                    if matches!(
                        f.reason,
                        crate::error::Reason::Curve(CurveFailure::LengthPastPieceCap { .. })
                    )
            ),
            "expected LengthPastPieceCap, got {err:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
