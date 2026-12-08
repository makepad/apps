
    use super::*;
    use crate::curve::curve::p2::ELLIPSE_TYPE;

    fn kernel() -> Kernel {
        Kernel::default()
    }

    fn circle(k: &Kernel, d0: f64, d1: f64, r: f64) -> Ellipse {
        Ellipse::new_circle(
            k,
            Point3::new(1.0, 2.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Extent1d::from_min_max(d0, d1),
            r,
            &EllipseOptions::default(),
        )
        .unwrap()
    }

    /// The refusal policy also accepts a valid mapping supplied by the turn-preserving
    /// mapping (#1846).
    #[test]
    fn step_interval_checks_allow_turn_preserving_mapping() {
        let k = kernel();
        let past = Extent1d::from_min_max(360.0, 540.0);
        for end in [360.0, 180.0] {
            let mut c = circle(&k, 0.0, end, 2.0);
            c.adjust_step_interval(&k, &past, None).unwrap();
            assert_eq!(c.anal_domain, past);
            let natural = c.base.natural_interval();
            assert!(natural.length() > 0.0);
            let start = c.base.evaluate_point(natural.min()).unwrap();
            let finish = c.base.evaluate_point(natural.max()).unwrap();
            assert!((start - Point3::new(3.0, 2.0, 3.0)).length() < 1e-12);
            assert!((finish - Point3::new(-1.0, 2.0, 3.0)).length() < 1e-12);
            c.edit_parameterization(&k, &past, true, None).unwrap();
            assert!(c
                .base
                .gw_nurb()
                .unwrap()
                .knots()
                .iter()
                .all(|v| v.is_finite()));
        }
    }

    #[test]
    fn invalid_step_interval_is_rejected_before_an_ellipse_edit() {
        let k = kernel();
        // An equal-angle request is not retained as a point arc: MakeNurb
        // expands it to a full turn, while the old converter still gives a
        // zero-length NURBS interval. Reject it rather than creating that pair.
        for interval in [
            Extent1d::from_value(90.0),
            Extent1d::from_raw(90.0, 0.0),
            Extent1d::from_raw(f64::NAN, 90.0),
            Extent1d::from_raw(0.0, f64::NAN),
            Extent1d::from_raw(0.0, f64::INFINITY),
            Extent1d::from_raw(-f64::MAX, f64::MAX),
        ] {
            let mut c = circle(&k, 0.0, 360.0, 2.0);
            let old = c.base.gw_nurb().unwrap().clone();
            assert!(matches!(
                c.adjust_step_interval(&k, &interval, None),
                Err(SolidError::InvalidInput { .. })
            ));
            assert_eq!(c.anal_domain, Extent1d::from_min_max(0.0, 360.0));
            assert_eq!(c.base.gw_nurb().unwrap(), &old);
        }
    }

    /// #428 (`WR-211`, the turn-preserving mapping of the fork's
    /// tangency-labs/smlib@5c0b5ed): a full circle moved a turn on to `[360, 540]` keeps
    /// half its NURBS length and starts where angle 0 is; a half circle moved there
    /// continues its NURBS interval in proportion. The knots stay finite.
    #[test]
    fn step_interval_past_a_turn_keeps_its_length_with_the_fix() {
        let k = kernel();
        let past = Extent1d::from_min_max(360.0, 540.0);
        for d1 in [360.0, 180.0] {
            let mut c = circle(&k, 0.0, d1, 2.0);
            c.adjust_step_interval(&k, &past, None).unwrap();
            assert_eq!(c.anal_domain, past);
            let nat = c.base.natural_interval();
            assert!(nat.max() > nat.min(), "[0, {d1}]");
            // the start is angle 0 again, the end angle 180: (1, 2, 3) +- 2 x
            let start = c.base.evaluate_point(nat.min()).unwrap();
            let end = c.base.evaluate_point(nat.max()).unwrap();
            assert!(
                (start - Point3::new(3.0, 2.0, 3.0)).length() < 1e-12,
                "{start:?}"
            );
            assert!(
                (end - Point3::new(-1.0, 2.0, 3.0)).length() < 1e-12,
                "{end:?}"
            );
        }
        let mut c = circle(&k, 0.0, 360.0, 2.0);
        c.adjust_step_interval(&k, &past, None).unwrap();
        c.base.edit_parameterization(&past).unwrap();
        let (knots, _) = c.base.knots(None).unwrap();
        assert!(knots.iter().all(|x| x.is_finite()), "{knots:?}");
    }

    #[test]
    fn circle_class_and_types() {
        let k = kernel();
        let c = circle(&k, 0.0, 90.0, 2.0);
        assert!(c.is_circle_class());
        assert_eq!(c.type_code(), CIRCLE_TYPE);
        assert!(c.kind_of(CIRCLE_TYPE));
        assert!(c.kind_of(ELLIPSE_TYPE));
        assert_eq!(c.class_string(), "SmCircle");
        assert_eq!(c.base().form, BSplineCurveForm::CircularArc);
        assert_eq!(c.radius(), 2.0);
        let (_, r, a, b) = c.is_arc(&k, 5, 0.0).unwrap().unwrap();
        assert_eq!((r, a, b), (2.0, 0.0, 90.0));
    }

    #[test]
    fn polar_round_trip_and_validity() {
        let k = kernel();
        let mut c = circle(&k, 0.0, 360.0, 2.0);
        let ivl = c.base().natural_interval();
        let s = c
            .convert_t_from_nurbs_to_step(&k, ivl.evaluate(0.3))
            .unwrap();
        let t = c.convert_t_from_step_to_nurbs(&k, s).unwrap();
        assert!((t - ivl.evaluate(0.3)).abs() < 1e-9);
        let mut l = AssertArray::new();
        assert!(c
            .assert_valid(&k, Some(&mut l), false, ObjectKey(1), ObjectKey(2))
            .unwrap());
        assert!(l.is_empty());
        // a table never set up from an ellipse converts nothing
        let err = PolarConversion::new()
            .convert_to_polar_parameter(&k, &c, ivl.evaluate(0.3))
            .unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::PolarConversionNotSetUp)
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR_NULL_POINTER)
        );
    }

    #[test]
    fn three_point_circle_and_copy() {
        let k = kernel();
        let c = Ellipse::circle_from_3_points(
            &k,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(-1.0, 0.0, 0.0),
            3,
            false,
        )
        .unwrap();
        assert!((c.radius() - 1.0).abs() < 1e-12);
        let d = c.copy(&k).unwrap();
        assert!(d.approx_eq(&c));
        assert!(d.is_circle_class());
    }

    #[test]
    fn reverse_and_trim() {
        let k = kernel();
        let mut c = circle(&k, 10.0, 100.0, 1.0);
        let ivl = c.base().natural_interval();
        let r = c.reverse_parameterization(&k, &ivl, None).unwrap();
        assert!(r.are_same(&ivl));
        assert!((c.step_interval().min() - 260.0).abs() < 1e-9);
        let mut t = Extent1d::from_min_max(ivl.evaluate(0.25), ivl.evaluate(0.75));
        c.trim(&k, &mut t, TrimMode::Notify).unwrap();
        assert!(c.polar_converter().is_polar_conversion_possible());
    }

    /// #1432: a full unit circle given as its rational quadratic NURBS (9 points,
    /// weights `1, s, 1, s, ..`, a plain B-spline) is recognised as that circle.
    #[test]
    fn is_nurb_curve_circle_full_unit_circle() {
        let k = kernel();
        let circle =
            Ellipse::create_canonical_circle(&k, &Axis2Placement::default(), 1.0, None, None)
                .unwrap();
        let nurbs = Curve::from(circle.base().copy());
        assert!(matches!(nurbs.kind(), CurveKind::BSpline(_)));
        let got = Ellipse::is_nurb_curve_circle(&k, &nurbs, None)
            .unwrap()
            .expect("a circle");
        assert!(got.is_circle_class());
        assert!((got.radius() - 1.0).abs() < 1e-12);
        let dom = got.step_interval();
        assert!((dom.max() - dom.min() - 360.0).abs() < 1e-9);
        assert!(got.base().gw_nurb().is_some());

        // already a circle: a copy
        let same = Ellipse::is_nurb_curve_circle(&k, &Curve::from(circle.copy(&k).unwrap()), None)
            .unwrap()
            .expect("a copy");
        assert!(same.is_circle_class());
        assert_eq!(same.radius(), 1.0);

        // a non-circular ellipse is rational degree 2 but not an arc
        let ell = Ellipse::create_canonical(&k, &Axis2Placement::default(), 2.0, 1.0, None, None)
            .unwrap();
        let none = Ellipse::is_nurb_curve_circle(&k, &Curve::from(ell.base().copy()), None);
        assert!(none.unwrap().is_none());
    }

    #[test]
    fn simple_offset_and_join() {
        let k = kernel();
        let c = circle(&k, 0.0, 90.0, 1.0);
        let (o, gap) = c
            .create_simple_offset(&k, 1e-6, Vec3::new(0.0, 0.0, 1.0), 0.5, false)
            .unwrap();
        assert_eq!(gap, 0.0);
        match o.kind() {
            CurveKind::Ellipse(e) => assert_eq!(e.radius(), 1.5),
            _ => panic!("not a circle"),
        }
        let mut a = circle(&k, 0.0, 90.0, 1.0);
        let b = Curve::from(circle(&k, 90.0, 180.0, 1.0));
        a.join_with(&k, 1, &b, 0, None, None).unwrap();
        assert!((a.step_interval().max() - 180.0).abs() < 1e-6);
        let line = Curve::from(BSplineCurve::create_degenerate_curve(3, Vec3::UNDEF).unwrap());
        let err = a.join_with(&k, 1, &line, 0, None, None).unwrap_err();
        assert_eq!(err.curve_failure(), Some(&CurveFailure::JoinOtherKind));
        assert_eq!(crate::error::upstream_status(&err), Some(1001));
        // a circle of another radius is no piece of this one
        let wider = Curve::from(circle(&k, 180.0, 270.0, 2.0));
        let err = a.join_with(&k, 1, &wider, 0, Some(1e-6), None).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::JoinMismatch {
                check: JoinCheck::RadiusX,
                off: 1.0,
                tolerance: 1e-6
            })
        );
        assert_eq!(crate::error::upstream_status(&err), Some(1001));
        // a circle's radius must be above zero
        let err = Ellipse::create_canonical_circle(&k, &Axis2Placement::default(), 0.0, None, None)
            .unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::RadiusNotPositive { radius: 0.0 })
        );
        assert_eq!(crate::error::upstream_status(&err), Some(1001));
    }

    #[test]
    fn two_d_conversion() {
        let k = kernel();
        let e = Ellipse::new(
            &k,
            Point3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Extent1d::from_min_max(0.0, 180.0),
            2.0,
            1.0,
            &EllipseOptions {
                dim: 2,
                ..EllipseOptions::default()
            },
        )
        .unwrap();
        assert_eq!(e.position().origin().z, 0.0);
        assert_eq!(e.base().dim, 2);
    }

    #[test]
    fn wr32_circle_offset_antiparallel_shrinks_positive_radius() {
        let k = kernel();
        let c = circle(&k, 0.0, 90.0, 1.0);
        let normal_neg_z = Vec3::new(0.0, 0.0, -1.0);

        // Positive offset distance with antiparallel normal shrinks radius
        let (o, gap) = c
            .create_simple_offset(&k, 1e-6, normal_neg_z, 0.4, false)
            .unwrap();
        assert_eq!(gap, 0.0);
        match o.kind() {
            CurveKind::Ellipse(e) => {
                assert!((e.radius() - 0.6).abs() < 1e-12);
            }
            _ => panic!("expected circle"),
        }

        // Negative offset distance with antiparallel normal expands radius
        let (o_neg, gap_neg) = c
            .create_simple_offset(&k, 1e-6, normal_neg_z, -0.4, false)
            .unwrap();
        assert_eq!(gap_neg, 0.0);
        match o_neg.kind() {
            CurveKind::Ellipse(e) => {
                assert!((e.radius() - 1.4).abs() < 1e-12);
            }
            _ => panic!("expected circle"),
        }
    }

    #[test]
    fn wr32_circle_offset_antiparallel_degenerate_radius() {
        let k = kernel();
        let c = circle(&k, 0.0, 90.0, 1.0);
        let normal_neg_z = Vec3::new(0.0, 0.0, -1.0);
        let tol = 1e-4;

        // Exact zero radius (1.0 - 1.0 = 0.0 < tol and >= -tol) -> degenerate curve
        let (o, gap) = c
            .create_simple_offset(&k, tol, normal_neg_z, 1.0, false)
            .unwrap();
        assert_eq!(gap, 0.0);
        match o.kind() {
            CurveKind::BSpline(b) => {
                assert!(b.is_degenerate(&k, tol, None).unwrap());
            }
            _ => panic!("expected degenerate BSplineCurve"),
        }

        // Slightly negative radius within approx_tol_3d (1.0 - 1.00005 = -5e-5 >= -1e-4) -> degenerate curve
        let (o2, gap2) = c
            .create_simple_offset(&k, tol, normal_neg_z, 1.0 + 5e-5, false)
            .unwrap();
        assert_eq!(gap2, 0.0);
        match o2.kind() {
            CurveKind::BSpline(b) => {
                assert!(b.is_degenerate(&k, tol, None).unwrap());
            }
            _ => panic!("expected degenerate BSplineCurve"),
        }
    }

    #[test]
    fn wr32_circle_offset_antiparallel_negative_radius_error() {
        let k = kernel();
        let c = circle(&k, 0.0, 90.0, 1.0);
        let normal_neg_z = Vec3::new(0.0, 0.0, -1.0);
        let tol = 1e-4;

        // Radius exceeds tolerance in negative direction (1.0 - 1.5 = -0.5 < -tol) -> error
        let err = c
            .create_simple_offset(&k, tol, normal_neg_z, 1.5, false)
            .unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::OffsetRadiusNegative {
                offset_radius: 1.0 - 1.5,
                tolerance: tol
            })
        );
        assert_eq!(crate::error::upstream_status(&err), Some(1001));
        assert_eq!(err.sm_status(), Some(1001));
        assert_eq!(
            err.operation(),
            "curve::ellipse::p1::Ellipse::create_simple_offset"
        );
    }

    #[test]
    fn wr32_circle_offset_parallel_normal_expands() {
        let k = kernel();
        let c = circle(&k, 0.0, 90.0, 1.0);
        let normal_pos_z = Vec3::new(0.0, 0.0, 1.0);
        let (o_fix, _) = c
            .create_simple_offset(&k, 1e-6, normal_pos_z, 0.4, false)
            .unwrap();
        match o_fix.kind() {
            CurveKind::Ellipse(e_fix) => assert!((e_fix.radius() - 1.4).abs() < 1e-12),
            _ => panic!("expected a circle"),
        }
    }

    fn tilted_axes(rot_z_deg: f64, tilt_x_deg: f64, flip_z: bool) -> (Vec3, Vec3) {
        let a = rot_z_deg.to_radians();
        let b = tilt_x_deg.to_radians();
        let (sa, ca) = (det::sin(a), det::cos(a));
        let (sb, cb) = (det::sin(b), det::cos(b));
        let ux = Vec3::new(ca, sa * cb, sa * sb);
        let mut uy = Vec3::new(-sa, ca * cb, ca * sb);
        if flip_z {
            uy = -uy;
        }
        (ux, uy)
    }

    fn project_xy(p: Point3) -> Point3 {
        Point3::new(p.x, p.y, 0.0)
    }

    fn assert_projected_matches_3d(k: &Kernel, orig_3d: &Ellipse, proj_2d: &mut Ellipse) {
        assert_eq!(proj_2d.base().dim, 2);
        let pos = proj_2d.position();
        assert_eq!(pos.origin().z, 0.0);
        assert_eq!(pos.x_axis().z, 0.0);
        assert_eq!(pos.y_axis().z, 0.0);
        assert!((pos.x_axis().length() - 1.0).abs() < 1e-12);
        assert!((pos.y_axis().length() - 1.0).abs() < 1e-12);
        assert!(pos.x_axis().dot(pos.y_axis()).abs() < 1e-12);

        let mut list = AssertArray::new();
        let ok = if proj_2d.is_circle_class() {
            proj_2d
                .polar
                .assert_valid(k, proj_2d, Some(&mut list), ObjectKey(2))
                .unwrap()
        } else {
            proj_2d
                .assert_valid(k, Some(&mut list), false, ObjectKey(1), ObjectKey(2))
                .unwrap()
        };
        assert!(ok, "{list:?}");
        assert!(list.is_empty());

        let nat_3d = orig_3d.base().natural_interval();
        let nat_2d = proj_2d.base().natural_interval();
        assert!((nat_3d.min() - nat_2d.min()).abs() < 1e-12);
        assert!((nat_3d.max() - nat_2d.max()).abs() < 1e-12);

        let crv_2d = Curve::from(proj_2d.clone());
        for i in 0..=24_u32 {
            let u = f64::from(i) / 24.0;
            let t = nat_2d.evaluate(u);
            let p3 = orig_3d.base().evaluate_point(t).unwrap();
            let expected = project_xy(p3);

            let p_nurb = proj_2d.base().evaluate_point(t).unwrap();
            assert!((p_nurb - expected).length() < 1e-11, "{p_nurb:?}");

            let p_crv = crv_2d.evaluate_point(k, t).unwrap();
            assert!((p_crv - expected).length() < 1e-11, "{p_crv:?}");

            let step_t = proj_2d.convert_t_from_nurbs_to_step(k, t).unwrap();
            let p_step = proj_2d.evaluate_step_point(step_t).unwrap();
            assert!((p_step - expected).length() < 1e-11, "{p_step:?}");

            let t_back = proj_2d.convert_t_from_step_to_nurbs(k, step_t).unwrap();
            let p_back = proj_2d.base().evaluate_point(t_back).unwrap();
            assert!((p_back - expected).length() < 1e-11, "{p_back:?}");
        }
    }

    /// `WR-31` (#2140): tilted 3D
    /// ellipses with both `+Z` and `-Z` orientations (trimmed arcs and full turns)
    /// project to exact 2D semi-axes, preserve `z_axis` orientation, and pass
    /// `AssertValid`.
    #[test]
    fn wr31_tilted_ellipse_matches_xy_projection_both_orientations() {
        let k_fix = kernel();
        let center = Point3::new(1.5, -2.5, 4.0);

        for flip_z in [false, true] {
            let (ux, uy) = tilted_axes(45.0, 60.0, flip_z);
            let expected_z = if flip_z { -1.0 } else { 1.0 };

            for (d0, d1) in [(20.0, 230.0), (0.0, 360.0), (-180.0, 180.0)] {
                let orig = Ellipse::new(
                    &k_fix,
                    center,
                    ux,
                    uy,
                    Extent1d::from_min_max(d0, d1),
                    3.0,
                    1.0,
                    &EllipseOptions::default(),
                )
                .unwrap();

                let mut proj = orig.clone();
                proj.convert_to_2d(&k_fix).unwrap();

                let rx = proj.x_radius();
                let ry = proj.y_radius();
                assert!((rx - ry).abs() > 1.0, "{rx} vs {ry}");
                assert!((rx * ry - 1.5).abs() < 1e-12);
                assert!((rx * rx + ry * ry - 6.25).abs() < 1e-12);
                assert!((proj.position().z_axis().z - expected_z).abs() < 1e-12);

                if (d1 - d0 - 360.0).abs() < 1e-9 {
                    let dom = proj.step_interval();
                    assert!((dom.length() - 360.0).abs() < 1e-12);
                    assert!(dom.min() >= -360.0 - 1e-12 && dom.max() <= 360.0 + 1e-12);
                }

                assert_projected_matches_3d(&k_fix, &orig, &mut proj);

                let mut crv = Curve::from(orig.clone());
                crv.convert_to_2d(&k_fix).unwrap();
                match crv.kind() {
                    CurveKind::Ellipse(e2) => {
                        assert!((e2.x_radius() - rx).abs() < 1e-12);
                        assert!((e2.y_radius() - ry).abs() < 1e-12);
                    }
                    _ => panic!("expected ellipse"),
                }
            }
        }
    }

    /// `WR-31` (#2140): a 3D `SmCircle` (`r = 2`) tilted 60 deg from the XY plane with
    /// rotated in-plane axes projects to semi-axes `{1, 2}`,
    /// including `inside_out` circles.
    #[test]
    fn wr31_tilted_circle_projection_unequal_semi_axes() {
        let k_fix = kernel();

        let (ux, uy) = tilted_axes(30.0, 60.0, false);
        let center = Point3::new(-3.0, 2.0, 5.0);

        for (d0, d1, inside_out) in [
            (0.0, 360.0, false),
            (0.0, 360.0, true),
            (-40.0, 110.0, false),
        ] {
            let opts = EllipseOptions {
                inside_out,
                ..EllipseOptions::default()
            };
            let orig = Ellipse::new_circle(
                &k_fix,
                center,
                ux,
                uy,
                Extent1d::from_min_max(d0, d1),
                2.0,
                &opts,
            )
            .unwrap();

            let mut c_fix = orig.clone();
            c_fix.convert_to_2d(&k_fix).unwrap();
            assert!(c_fix.is_circle_class());
            assert!(!c_fix.is_circle());
            let min_r = c_fix.x_radius().min(c_fix.y_radius());
            let max_r = c_fix.x_radius().max(c_fix.y_radius());
            assert!((min_r - 1.0).abs() < 1e-12, "{min_r}");
            assert!((max_r - 2.0).abs() < 1e-12, "{max_r}");

            assert_projected_matches_3d(&k_fix, &orig, &mut c_fix);
        }
    }

    /// `WR-31` (#2140): perpendicular projected axes, edge-on degenerate projections,
    /// and the single-root linear quadratic fallback (`radius_y == 0` with nonzero
    /// `x_dot_y`).
    #[test]
    fn wr31_perpendicular_and_edge_on_degenerate_projections() {
        let k_fix = kernel();
        let center = Point3::new(0.5, -1.0, 2.0);

        // 1. Projected axes remain perpendicular (|x_dot_y| < EFF_ZERO): the
        // radii hold and preserve [-360, 0] full-turn domains.
        let perp_x = Vec3::new(1.0, 0.0, 0.0);
        let perp_y = Vec3::new(0.0, 0.5, 0.75_f64.sqrt());
        for (d0, d1) in [(15.0, 200.0), (-360.0, 0.0)] {
            let orig = Ellipse::new(
                &k_fix,
                center,
                perp_x,
                perp_y,
                Extent1d::from_min_max(d0, d1),
                4.0,
                1.5,
                &EllipseOptions::default(),
            )
            .unwrap();
            let mut e_fix = orig.clone();
            e_fix.convert_to_2d(&k_fix).unwrap();
            assert!((e_fix.x_radius() - 4.0).abs() < 1e-12);
            assert!((e_fix.y_radius() - 0.75).abs() < 1e-12);
            assert_projected_matches_3d(&k_fix, &orig, &mut e_fix);
        }

        // 2. Edge-on 3D ellipses (plane perpendicular to XY with rotated axes so
        // |x_dot_y| == 0.5): one semi-axis collapses to 0 and both axes stay in XY.
        let (edge_x, edge_y) = tilted_axes(45.0, 90.0, false);
        let mut edge = Ellipse::new(
            &k_fix,
            center,
            edge_x,
            edge_y,
            Extent1d::from_min_max(0.0, 180.0),
            3.0,
            2.0,
            &EllipseOptions::default(),
        )
        .unwrap();
        edge.convert_to_2d(&k_fix).unwrap();
        let edge_min = edge.x_radius().min(edge.y_radius());
        let edge_max = edge.x_radius().max(edge.y_radius());
        assert!(edge_min < 1e-14, "{edge_min}");
        assert!((edge_max - 6.5_f64.sqrt()).abs() < 1e-12, "{edge_max}");
        let edge_pos = edge.position();
        assert_eq!(edge_pos.x_axis().z, 0.0);
        assert_eq!(edge_pos.y_axis().z, 0.0);
        assert!(edge_pos.x_axis().dot(edge_pos.y_axis()).abs() < 1e-12);

        let s = 0.5_f64.sqrt();
        let mut yz_fix = Ellipse::new(
            &k_fix,
            center,
            Vec3::new(0.0, s, s),
            Vec3::new(0.0, s, -s),
            Extent1d::from_min_max(0.0, 180.0),
            3.0,
            1.0,
            &EllipseOptions::default(),
        )
        .unwrap();
        yz_fix.convert_to_2d(&k_fix).unwrap();
        let yz_min = yz_fix.x_radius().min(yz_fix.y_radius());
        let yz_max = yz_fix.x_radius().max(yz_fix.y_radius());
        assert!(yz_min < 1e-14, "{yz_min}");
        assert!((yz_max - 5.0_f64.sqrt()).abs() < 1e-12, "{yz_max}");
        assert_eq!(yz_fix.position().x_axis().z, 0.0);
        assert_eq!(yz_fix.position().y_axis().z, 0.0);

        // 3. Linear quadratic (sols.len() == 1 when radius_y == 0 with |x_dot_y| > 0):
        // uses theta_x_rad + HALF_PI without reading a missing second root.
        let (lin_x, lin_y) = tilted_axes(45.0, 60.0, false);
        let mut lin = Ellipse::new(
            &k_fix,
            center,
            lin_x,
            lin_y,
            Extent1d::from_min_max(0.0, 180.0),
            3.0,
            1.0,
            &EllipseOptions::default(),
        )
        .unwrap();
        lin.radius_y = 0.0;
        lin.convert_to_2d(&k_fix).unwrap();
        assert!((lin.x_radius() - 3.0 * 0.625_f64.sqrt()).abs() < 1e-12);
        assert!(lin.y_radius() < 1e-14, "{}", lin.y_radius());
        let lin_pos = lin.position();
        assert_eq!(lin_pos.x_axis().z, 0.0);
        assert_eq!(lin_pos.y_axis().z, 0.0);
        assert!(lin_pos.x_axis().dot(lin_pos.y_axis()).abs() < 1e-12);
    }

    /// WR-741's near-line ellipse as the part's last cut leaves it: a slanted face meets a
    /// notch cylinder of radius 8 whose axis it nearly holds, in an ellipse of radii 1.8e7
    /// and 8 over 1.3e-4 degrees (SolidCraft's `periph_case_R` minus `t24`; its data as the
    /// cut made them), with its NURB's middle control point moved by `moved` across the
    /// line (along y, the ellipse's minor axis).
    fn near_line_ellipse(k: &Kernel, moved: f64) -> Ellipse {
        let w = |x: f64, y: f64, z: f64, w: f64| crate::nurbs::math::CPoint { x, y, z, w };
        let mut pw = [
            w(
                13.253602627358246,
                1.4999999999963078,
                -16.00000000516967,
                0.999999999999005,
            ),
            w(
                14.619122958128635,
                1.4999999999894964,
                -35.49973670088171,
                0.9999999999989054,
            ),
            w(
                15.984680084201354,
                1.499999999965369,
                -54.99999883617046,
                1.0,
            ),
        ];
        pw[1].y += moved * pw[1].w;
        let t = 0.4545515805799034;
        let nurb = BSplineCurve::from_data(3, 2, 5, 2, &pw, &[t, t, t, 1.0, 1.0, 1.0]).unwrap();
        Ellipse::new(
            k,
            Point3::new(12.307600253960118, -6.499999999999879, -2.4910124205052853),
            Vec3::new(
                -0.0698565549801471,
                2.2800287367674085e-15,
                0.997557046853114,
            ),
            Vec3::new(
                1.1061963785363063e-13,
                1.0000000000000002,
                5.460818600824158e-15,
            ),
            Extent1d::from_min_max(90.00004337355625, 90.00016859157368),
            17888859.871344022,
            8.0,
            &EllipseOptions {
                nurb: Some(&nurb),
                ..EllipseOptions::default()
            },
        )
        .unwrap()
    }

    /// WR-741: the near-line ellipse's NURB is exact, but its analytic form is
    /// evaluated to about `rx` times an ulp of its angle. At one of the check's samples its
    /// NURB and STEP points lie farther apart than upstream's `100 SM_EFF_ZERO (1 + |p|)`
    /// (4.6e-9 against 1.7e-9 at its start), within the rounding the evaluation carries,
    /// and the check passes it; moved 1e-6 or 1e-3 off the line, it is refused. An ordinary ellipse
    /// (radii 8 and 5) whose NURB has a control point moved 1e-8, about 5e-9 off the curve,
    /// is still refused: the rounding is 2.5e-14 there.
    #[test]
    fn a_near_line_ellipse_passes_with_the_rounding_its_radii_carry() {
        let k = kernel();
        let mut e = near_line_ellipse(&k, 0.0);
        let beyond_upstream = (0..5).any(|ii| {
            let step_t = e.anal_domain.evaluate(f64::from(ii) / 4.0);
            let nurb_t = e
                .polar
                .convert_to_nurbs_parameter_or_written(&k, &e, step_t, 0.0)
                .unwrap()
                .unwrap();
            let p = e.base.evaluate_point(nurb_t).unwrap();
            (p - e.step_point(step_t)).length() > EFF_ZERO * 100.0 * (1.0 + p.max_dimension())
        });
        assert!(beyond_upstream, "upstream's tolerance passes it");
        assert!(e
            .assert_valid(&k, None, false, ObjectKey(0), ObjectKey(0))
            .unwrap());
        // The same ellipse with its NURB moved 1e-3 off the line at its middle control point
        // (about 5e-4 off the curve, far beyond the 5.6e-8 the rounding allows) is refused.
        assert!(
            !near_line_ellipse(&k, 1e-3)
                .assert_valid(&k, None, false, ObjectKey(0), ObjectKey(0))
                .unwrap(),
            "a near-line ellipse whose NURB is moved 1e-3"
        );
        // Just above the bound: moved 1e-6 it is refused too (1.16e-6 against 5.88e-8, 20x), so the
        // bound is tight; measured, 1e-7 is already refused (1.12e-7, 1.9x) and 1e-8 passes.
        assert!(
            !near_line_ellipse(&k, 1e-6)
                .assert_valid(&k, None, false, ObjectKey(0), ObjectKey(0))
                .unwrap(),
            "a near-line ellipse whose NURB is moved 1e-6"
        );

        let (o, x, y) = (
            Point3::new(1.0, 2.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let arc = Extent1d::from_min_max(0.0, 90.0);
        let exact = Ellipse::new(&k, o, x, y, arc, 8.0, 5.0, &EllipseOptions::default()).unwrap();
        let made = exact.base.nurb.as_ref().unwrap();
        let mut pw = made.cpts().to_vec();
        pw[1].z += 1e-8 * pw[1].w;
        let off = BSplineCurve::from_data(3, made.n(), made.m(), made.degree(), &pw, made.knots())
            .unwrap();
        let mut e = Ellipse::new(
            &k,
            o,
            x,
            y,
            arc,
            8.0,
            5.0,
            &EllipseOptions {
                nurb: Some(&off),
                ..EllipseOptions::default()
            },
        )
        .unwrap();
        assert!(
            !e.assert_valid(&k, None, false, ObjectKey(0), ObjectKey(0))
                .unwrap(),
            "an ordinary ellipse whose NURB is moved 1e-8"
        );
    }

    /// The trimmed arc of the fork's capi test `scenario_ellipse_trimmed_just_short_of_its_seam`
    /// (tangency-labs/smlib 4e0d0e8): radii 0.5 and sqrt(0.5) over 313.53 to 360 degrees,
    /// trimmed 2.57e-8 of its NURBS parameter (1.17e-6 degrees) short of its end. Returns
    /// the STEP domain's end, the trimmed end's own polar angle and the largest distance
    /// between the STEP and NURBS points at 65 STEP angles.
    fn trimmed_just_short_of_its_seam(k: &Kernel) -> (f64, f64, f64) {
        let o = Point3::new(79.95, 1.0, 29.5);
        let (x, y) = (Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 0.0));
        let (rx, ry) = (0.5, 0.5_f64.sqrt());
        let arc = Extent1d::from_min_max(313.531_199_289_226_44, 360.0);
        let mut e = Ellipse::new(k, o, x, y, arc, rx, ry, &EllipseOptions::default()).unwrap();
        let nat = e.base.natural_interval();
        let mut piece = Extent1d::from_min_max(nat.min(), nat.evaluate(0.999_999_974_279_909_61));
        e.trim(k, &mut piece, TrimMode::Notify).unwrap();
        let (nurb, step) = (e.base.natural_interval(), e.step_interval());
        let d = e.base.evaluate_point(nurb.max()).unwrap() - o;
        let mut angle = det::atan2(rx / ry * d.dot(y), d.dot(x)) * 180.0 / PI;
        if angle < 0.0 {
            angle += 360.0;
        }
        let mut off = 0.0_f64;
        for i in 0..=64 {
            let deg = step.evaluate(f64::from(i) / 64.0);
            let t = e.convert_t_from_step_to_nurbs(k, deg).unwrap();
            let a = e.base.evaluate_point(t).unwrap();
            let b = e.evaluate_step_point(deg).unwrap();
            off = off.max((a - b).length());
        }
        (step.max(), angle, off)
    }

    /// WR-719 (the fork's cbeb14b): an open arc trimmed just short of its seam ends its
    /// STEP domain at its end's own angle, its STEP and NURBS points within the fork
    /// test's 1e-10 (upstream's set-up snaps the end to 360 and the points are ~1.4e-8
    /// apart).
    #[test]
    fn open_arc_trimmed_short_of_its_seam_keeps_its_end_angle() {
        let k = kernel();
        let (end, angle, off) = trimmed_just_short_of_its_seam(&k);
        assert!(angle < 360.0 - 1e-6, "{angle}");
        assert!((end - angle).abs() <= 1e-9, "{end} against {angle}");
        assert!(off <= 1e-10, "{off}");
    }

    #[test]
    fn optional_copy_allowance_does_not_throttle_the_separate_source_frame_observer() {
        use crate::geom::context::ProofWork;
        use crate::nurbs::b_spline_curve_n_lib::CopySourceOutcome;
        let actual = kernel();
        let source = circle(&actual, 0.0, 360.0, 2.0);
        let mut query = kernel();
        let work = ProofWork::new(100);
        query.context.set_proof_work(Some(work.clone()));
        assert!(matches!(
            source.copy_with_source(&query),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert!(work.is_disabled());
        // Same source, actual Boolean Kernel: a frame witness is not a quota.
        let (copied, outcome) = source.copy_with_source(&actual).unwrap();
        assert_eq!(outcome, CopySourceOutcome::Preserved);
        assert!(source
            .base()
            .gw_nurb()
            .unwrap()
            .same_definition(copied.base().gw_nurb().unwrap()));
        assert!(actual.context.proof_work().is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
