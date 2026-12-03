
    use super::*;

    fn kernel() -> Kernel {
        Kernel::default()
    }

    fn circle(k: &Kernel, d0: f64, d1: f64, r: f64, inside_out: bool) -> Ellipse {
        let opts = EllipseOptions {
            inside_out,
            ..EllipseOptions::default()
        };
        Ellipse::new(
            k,
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::X,
            Vec3::Y,
            Extent1d::from_min_max(d0, d1),
            r,
            r,
            &opts,
        )
        .expect("circle")
    }

    /// A circle of radius 2 at (1, 2, 3) mirrored in the plane x = 0, with its NURB and with
    /// the NURB dropped: both copies are circles of radius 2 that evaluate, at each parameter,
    /// to the mirror `(-x, y, z)` of the source's point (WR-21139). Without a NURB the copy
    /// gets one from the mirrored placement, as the B-spline mirror made one before.
    #[test]
    fn a_mirrored_circle_evaluates_with_or_without_a_nurb() {
        let k = kernel();
        let plane = Axis2Placement::new(Vec3::ZERO, Vec3::Y, Vec3::Z);
        let source = circle(&k, 0.0, 360.0, 2.0, false);
        let mut bare = source.copy(&k).expect("copy");
        bare.base_mut().nurb = None;
        let d = source.base().natural_interval();
        for mirrored in [
            source.create_mirror_curve(&k, &plane).expect("mirror"),
            bare.create_mirror_curve(&k, &plane)
                .expect("mirror without a NURB"),
        ] {
            assert!(mirrored.is_circle() && (mirrored.radius() - 2.0).abs() < 1e-12);
            for i in 0..=8 {
                let t = d.evaluate(f64::from(i) / 8.0);
                let p = source.base().evaluate_point(t).expect("source point");
                let q = mirrored.base().evaluate_point(t).expect("mirrored point");
                let want = Vec3::new(-p.x, p.y, p.z);
                assert!((q - want).length() < 1e-12, "{q:?}, expected {want:?}");
            }
        }
    }

    #[test]
    fn full_circle_has_polar_tables() {
        let k = kernel();
        let c = circle(&k, 0.0, 360.0, 2.0, false);
        assert!(c.base().gw_nurb().is_some());
        let pc = c.polar_converter();
        assert!(pc.is_polar_conversion_possible());
        assert_eq!(pc.angles().len(), pc.natural_knots().len());
        assert_eq!(pc.exact_conversion().len() + 1, pc.angles().len());
        assert_eq!(pc.angles().first().copied(), Some(0.0));
        assert_eq!(pc.angles().last().copied(), Some(360.0));
        assert!(pc.exact_conversion().iter().all(|&b| b));
        assert!(c.is_circle());
        assert_eq!(c.base().form(), BSplineCurveForm::EllipticArc);
    }

    #[test]
    fn issue_1518_short_arc_inverts_each_point_to_itself() {
        // The 70.9232 x 16 ellipse of #1518 on an arc 7e-5 degrees long, shorter than
        // the angular tolerance (1e-4 degrees); atan2 puts its points a period up.
        let k = kernel();
        let (d0, d1) = (-10.0, -10.0 + 7.0e-5);
        let e = Ellipse::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent1d::from_min_max(d0, d1),
            70.9232,
            16.0,
            &EllipseOptions::default(),
        )
        .expect("ellipse");
        let fractions = [0.25, 0.5, 0.75, 1.0];
        let points: Vec<(f64, Point3)> = fractions
            .iter()
            .map(|f| {
                let a = d0 + f * (d1 - d0);
                (a, e.evaluate_step_point(a).expect("step point"))
            })
            .collect();

        // each point inverts to its own angle, not to the arc's start (the pinned C++
        // returns -10 for all four)
        for &(a, p) in &points {
            let t = e.step_inversion(&k, p, false, 0.0).0;
            assert!((t - a).abs() <= 1e-9 * a.abs(), "{a}: {t}");
        }
    }

    #[test]
    fn step_and_nurb_parameters_agree() {
        let k = kernel();
        for io in [false, true] {
            let c = circle(&k, -30.0, 200.0, 1.5, io);
            for a in [-30.0, 0.0, 45.0, 90.0, 133.3, 200.0] {
                let t = c.convert_t_from_step_to_nurbs(&k, a).expect("convert");
                let p = c.base().evaluate_point(t).expect("eval");
                let q = c.evaluate_step_point(a).expect("step");
                assert!(p.distance(q) < 1e-9, "{a} {io}: {p:?} {q:?}");
            }
        }
    }

    #[test]
    fn polar_set_up_bounds_period_shifts() {
        let k = kernel();
        // A quarter circle whose STEP interval is moved far away after its NURB is
        // made, as the cone's iso-curves are.
        let arc = |start: f64| {
            let mut e = Ellipse::new_circle(
                &k,
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Extent1d::from_min_max(0.0, 90.0),
                1.0,
                &EllipseOptions::default(),
            )
            .expect("circle");
            e.set_step_interval(Extent1d::from_min_max(start, start + 90.0));
            e
        };
        // Far but reachable: the angles shift into place as upstream.
        let mut e = arc(1e8);
        e.set_up_polar_conversion(&k).expect("set-up");
        assert!(e.polar.is_polar_conversion_possible());
        assert!((e.step_interval().mid() - (1e8 + 45.0)).abs() <= 180.0);
        // The largest angles that shift within the bound.
        let edge = 360.0 * (MAX_PERIOD_SHIFTS - 3) as f64;
        for (lo, hi) in [(edge - 90.0, edge), (-edge, 90.0 - edge)] {
            let mut e = arc(lo);
            e.set_step_interval(Extent1d::from_min_max(lo, hi));
            e.set_up_polar_conversion(&k)
                .expect("largest angles that shift within MAX_PERIOD_SHIFTS");
            assert!(e.polar.is_polar_conversion_possible());
        }
        // Upstream never ends: adding a turn no longer changes the midpoint.
        // Representable shifts beyond the bound stop as well.
        for start in [
            9.223_372_036_854_776e18,
            -9.223_372_036_854_776e18,
            1e12,
            -1e12,
        ] {
            let mut e = arc(start);
            let original = e.step_interval();
            for _ in 0..2 {
                let err = e.set_up_polar_conversion(&k).unwrap_err();
                assert!(matches!(err, SolidError::NotConverged { .. }), "{err:?}");
                assert!(!e.polar.is_polar_conversion_possible());
                assert_eq!(e.step_interval().min(), original.min());
                assert_eq!(e.step_interval().max(), original.max());
            }
        }
    }

    #[test]
    fn step_inversion_round_trips() {
        let k = kernel();
        let e = Ellipse::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent1d::from_min_max(0.0, 360.0),
            3.0,
            1.0,
            &EllipseOptions::default(),
        )
        .expect("ellipse");
        assert!(!e.is_circle());
        for a in [10.0, 100.0, 250.0] {
            let p = e.evaluate_step_point(a).expect("p");
            let (b, loc) = e.step_inversion(&k, p, true, 0.0);
            assert!((a - b).abs() < 1e-9);
            assert_eq!(loc, Some(CurveLocationType::Interior));
        }
        // the seam returns the domain start
        let p = e.evaluate_step_point(360.0).expect("p");
        let (b, loc) = e.step_inversion(&k, p, true, 0.0);
        assert_eq!(b, 0.0);
        assert_eq!(loc, Some(CurveLocationType::Seam));
    }

    #[test]
    fn max_analytic_domain_cases() {
        let mut e = Ellipse::empty(3);
        for (d, m) in [
            ((0.0, 360.0), (0.0, 360.0)),
            ((10.0, 20.0), (0.0, 360.0)),
            ((-50.0, -20.0), (-360.0, 0.0)),
            ((-50.0, 20.0), (-50.0, 310.0)),
        ] {
            e.set_step_interval(Extent1d::from_min_max(d.0, d.1));
            let r = e.max_analytic_domain();
            assert_eq!((r.min(), r.max()), m);
        }
    }

    #[test]
    fn drop_point_on_circle() {
        let k = kernel();
        let c = circle(&k, 0.0, 360.0, 2.0, false);
        let ivl = c.base().natural_interval();
        let p = Vec3::new(1.0, 2.0, 3.0) + Vec3::new(0.0, 5.0, 1.0);
        let sols = c
            .drop_point_fast::<i64>(
                &k,
                &ivl,
                SolverOperation::Minimize,
                p,
                None,
                1e-6,
                None,
                SolutionRequested::All,
                Some(7),
            )
            .expect("drop");
        assert_eq!(sols.len(), 1);
        let s = sols.first().expect("sol");
        let q = c.base().evaluate_point(s.start.parameters[0]).expect("q");
        assert!(q.distance(Vec3::new(1.0, 4.0, 3.0)) < 1e-9);
        assert_eq!(s.objects[0], Some(7));

        // a point on the axis gives both ends
        let sols = c
            .drop_point_fast::<i64>(
                &k,
                &ivl,
                SolverOperation::Minimize,
                Vec3::new(1.0, 2.0, 9.0),
                None,
                1e-6,
                None,
                SolutionRequested::All,
                None,
            )
            .expect("drop");
        assert_eq!(sols.len(), 2);

        // ellipses are not supported
        let e = Ellipse::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent1d::from_min_max(0.0, 360.0),
            3.0,
            1.0,
            &EllipseOptions::default(),
        )
        .expect("ellipse");
        let err = e
            .drop_point_fast::<i64>(
                &k,
                &ivl,
                SolverOperation::Minimize,
                p,
                None,
                1e-6,
                None,
                SolutionRequested::All,
                None,
            )
            .unwrap_err();
        assert!(
            matches!(
                err.curve_failure(),
                Some(CurveFailure::FastDropUnavailable {
                    reason: FastDropBlock::NoPolarConversion | FastDropBlock::NotACircle
                })
            ),
            "{err:?}"
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        // a circle, but a solve that is neither a minimisation nor an intersection
        let full = circle(&k, 0.0, 360.0, 1.0, false);
        let err = full
            .drop_point_fast::<i64>(
                &k,
                &ivl,
                SolverOperation::Maximize,
                p,
                None,
                1e-6,
                None,
                SolutionRequested::All,
                None,
            )
            .unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::FastDropUnavailable {
                reason: FastDropBlock::Operation
            })
        );
        // more derivatives than the analytic form gives
        assert_eq!(
            full.evaluate_step(0.0, 4).unwrap_err().curve_failure(),
            Some(&CurveFailure::TooManyDerivatives { asked: 4, most: 3 })
        );
        // an empty ellipse has no NURB to set its polar conversion up from
        let mut empty = Ellipse::empty(3);
        let err = empty.set_up_polar_conversion(&k).unwrap_err();
        assert_eq!(err.curve_failure(), Some(&CurveFailure::EllipseWithoutNurb));
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
    }

    #[test]
    fn point_solve_keeps_a_nonzero_arc_parameter_domain() {
        let k = kernel();
        let interval = Extent1d::from_min_max(0.999_999_999_998_075_2, 1.0);
        let mut arc = circle(&k, 0.0, 90.0, 2.0, false);
        // The same quarter circle on a short parameter interval is still a
        // quarter circle. Query wrappers must not clean up its knots on copying.
        arc.base.edit_parameterization(&interval).unwrap();
        arc.set_up_polar_conversion(&k).unwrap();
        let original = arc.base.gw_nurb().unwrap().clone();
        let point = arc.base.evaluate_point(interval.mid()).unwrap();
        let solutions = ellipse_global_point_solve::<()>(&k, &arc, &interval, point, 1e-8)
            .expect("a known point on the quarter circle is found");
        assert!(!solutions.is_empty());
        assert!(solutions.iter().any(|s| {
            interval.contains_value(s.start.parameters[0], 0.0)
                && arc
                    .base
                    .evaluate_point(s.start.parameters[0])
                    .unwrap()
                    .distance(point)
                    <= 1e-8
        }));
        assert_eq!(arc.base.gw_nurb(), Some(&original));
    }

    #[test]
    fn angle_param_conversion() {
        let t = PolarConversion::angle_param_to_nurb_param(0.0, 1.0, 0.0, 90.0, 45.0, (1.0, 1.0))
            .expect("t");
        assert!((t - 0.5).abs() < 1e-12);
        assert_eq!(
            PolarConversion::angle_param_to_nurb_param(0.0, 1.0, 0.0, 90.0, 0.0, (1.0, 1.0))
                .expect("t"),
            0.0
        );
        let err =
            PolarConversion::angle_param_to_nurb_param(0.0, 1.0, 0.0, 90.0, 120.0, (1.0, 1.0))
                .unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::AngleOutsideArc {
                angle_deg: 120.0,
                start_deg: 0.0,
                end_deg: 90.0
            })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
    }

    /// The left part of a quarter of the unit circle split at `f` by de Casteljau, in
    /// homogeneous coordinates `(w x, w y, w)`: a span whose end weights differ
    /// (`1` and `(1 - f)^2 + 2 f (1 - f) cos 45 + f^2`), as an arc split off a longer arc
    /// away from its middle has them. The NURB parameter converted from a polar angle
    /// must give the circle's point at that angle, `(cos a, sin a)`, to rounding: the
    /// evaluation below is the span's Bernstein form, a handful of roundings of 1.
    #[test]
    fn angle_param_conversion_is_exact_on_a_span_with_unequal_end_weights() {
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let quarter = [[1.0, 0.0, 1.0], [c, c, c], [0.0, 1.0, 1.0]];
        let lerp =
            |a: [f64; 3], b: [f64; 3], t: f64| [0, 1, 2].map(|i| (1.0 - t) * a[i] + t * b[i]);
        let f = 0.8;
        let q1 = lerp(quarter[0], quarter[1], f);
        let q2 = lerp(q1, lerp(quarter[1], quarter[2], f), f);
        let span = [quarter[0], q1, q2];
        let (w0, w2) = (span[0][2], span[2][2]);
        assert!((w0 - w2).abs() > 0.09, "end weights {w0}, {w2}");
        let end_deg = det::atan2(q2[1], q2[0]).to_degrees();
        let point = |u: f64| {
            let b = [(1.0 - u) * (1.0 - u), 2.0 * u * (1.0 - u), u * u];
            let h = [0, 1, 2].map(|i| b[0] * span[0][i] + b[1] * span[1][i] + b[2] * span[2][i]);
            (h[0] / h[2], h[1] / h[2])
        };
        let mut worst = 0.0_f64;
        for i in 1..20 {
            let angle_deg = end_deg * f64::from(i) / 20.0;
            let u = PolarConversion::angle_param_to_nurb_param(
                0.0,
                1.0,
                0.0,
                end_deg,
                angle_deg,
                (w0, w2),
            )
            .expect("u");
            let (x, y) = point(u);
            let a = angle_deg.to_radians();
            worst = worst.max(det::hypot(x - det::cos(a), y - det::sin(a)));
        }
        assert!(worst < 1e-14, "worst distance {worst}");
    }

    /// An end weight must be positive and finite even when the angle is at an end, which
    /// otherwise answers that end before the weights are looked at. A non-arc span is refused
    /// for every angle in it.
    #[test]
    fn angle_param_conversion_refuses_end_weights_that_are_not_an_arc() {
        let bad = [
            (0.0, 1.0),
            (-1.0, 1.0),
            (f64::NAN, 1.0),
            (f64::INFINITY, 1.0),
            (1.0, f64::NAN),
            (1.0, 0.0),
        ];
        for weights in bad {
            for angle_deg in [0.0, 45.0, 90.0] {
                let got = PolarConversion::angle_param_to_nurb_param(
                    0.0, 1.0, 0.0, 90.0, angle_deg, weights,
                );
                assert!(
                    got.is_err(),
                    "weights {weights:?} at {angle_deg} gave {got:?}"
                );
            }
        }
    }

    #[test]
    fn intersections_early_outs() {
        let k = kernel();
        let a = circle(&k, 0.0, 360.0, 1.0, false);
        let ivl = a.base().natural_interval();
        // same object
        let r = a
            .intersect_with_ellipse::<i64>(&k, &ivl, &a, &ivl, 1e-6, 0.0, None, None)
            .expect("same");
        assert!(!r.needs_more_intersections);
        // parallel planes far apart
        let b = Ellipse::new(
            &k,
            Vec3::new(1.0, 2.0, 10.0),
            Vec3::X,
            Vec3::Y,
            Extent1d::from_min_max(0.0, 360.0),
            1.0,
            1.0,
            &EllipseOptions::default(),
        )
        .expect("b");
        let r = a
            .intersect_with_ellipse::<i64>(&k, &ivl, &b, &ivl, 1e-6, 0.0, None, None)
            .expect("far");
        assert!(!r.needs_more_intersections);
        assert!(r.solutions.is_empty());
        // crossing circles: two intersections through the point solver
        let c = Ellipse::new(
            &k,
            Vec3::new(2.0, 2.0, 3.0),
            Vec3::X,
            Vec3::Y,
            Extent1d::from_min_max(0.0, 360.0),
            1.5,
            1.5,
            &EllipseOptions::default(),
        )
        .expect("c");
        let r = a
            .intersect_with_ellipse::<i64>(&k, &ivl, &c, &ivl, 1e-6, 0.0, None, None)
            .expect("crossing");
        assert_eq!(r.solutions.len(), 2);
    }

    #[test]
    fn transform_moves_and_scales() {
        let k = kernel();
        let mut c = circle(&k, 0.0, 180.0, 1.0, false);
        let mv = Axis2Placement::new(Vec3::new(5.0, 0.0, 0.0), Vec3::X, Vec3::Y);
        c.transform(&k, &mv, Some(Vec3::new(2.0, 2.0, 2.0)))
            .expect("transform");
        assert_eq!(c.x_radius(), 2.0);
        let p = c.evaluate_step_point(0.0).expect("p");
        let t = c.base().natural_interval().min();
        let q = c.base().evaluate_point(t).expect("q");
        assert!(p.distance(q) < 1e-9);
        let err = c
            .transform(&k, &mv, Some(Vec3::new(1.0, 2.0, 1.0)))
            .unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::NonUniformScale {
                scale: Vec3::new(1.0, 2.0, 1.0)
            })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        let err = c.transform(&k, &mv, Some(Vec3::ZERO)).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::ZeroScale { scale: 0.0 })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
    }

    #[test]
    fn degenerate_and_types() {
        let k = kernel();
        let c = circle(&k, 0.0, 1e-3, 1.0, false);
        assert!(c.is_degenerate(1e-3));
        assert!(!c.is_degenerate(1e-6));
        assert!(Ellipse::is_kind_of(Ellipse::TYPE));
        assert!(Ellipse::is_kind_of(BSplineCurve::TYPE));
        assert_eq!(c.type_string(), "SmEllipse_TYPE");
        assert_eq!(c.class_string(), "SmEllipse");
        assert_eq!(c.is_domain_boundary(), SurfParamType::Neither);
        assert!(c.approx_eq(&c.clone()));
    }

    #[test]
    fn out_of_bounds_flag_controls_evaluation_without_editing_geometry() {
        let k = kernel();
        let mut c = circle(&k, 15.0, 225.0, 2.0, false);
        let nurb = c.base().gw_nurb().unwrap().clone();
        let interval = c.step_interval();
        let clamped = c.base().evaluate_point(-0.1).unwrap();
        c.set_out_of_bounds_enabled(true);
        let extended = c.base().evaluate_point(-0.1).unwrap();
        assert_ne!(clamped, extended);
        assert_eq!(c.base().gw_nurb(), Some(&nurb));
        assert_eq!(c.step_interval(), interval);
        c.set_out_of_bounds_enabled(false);
        assert_eq!(c.base().evaluate_point(-0.1).unwrap(), clamped);
    }

    /// WR-787 for a line (#14599): a line in the circle's plane 5e-6 inside a circle of
    /// radius 10 touches it once below a contact tolerance of 1e-5 (through
    /// `Line::intersect_with_ellipse` too) and crosses it twice, 0.02 apart, without one. A
    /// line tilted 3° out of the plane through a point of the circle, whose projection is
    /// 5e-6 inside it, still meets it at that point: its chord's midpoint lies 5e-4 off the
    /// line. An arc that starts on the line at a crossing touches it at its start.
    #[test]
    fn a_line_a_hair_inside_a_circle_touches_it_only_in_its_plane() {
        let k = kernel();
        let a = circle(&k, 0.0, 360.0, 10.0, false);
        let ivl = a.base().natural_interval();
        let (c, delta) = (Vec3::new(1.0, 2.0, 3.0), 5e-6);
        let flat = Line::from_points(
            c + Vec3::new(-20.0, 10.0 - delta, 0.0),
            c + Vec3::new(20.0, 10.0 - delta, 0.0),
            3,
        );
        let flat_ivl = flat.natural_interval();
        for (contact, want) in [(1e-5, 1), (0.0, 2)] {
            let r = flat
                .intersect_with_ellipse::<i64>(&k, &flat_ivl, &a, &ivl, 1e-5, contact, None, None)
                .expect("flat");
            assert_eq!(r.solutions.len(), want, "contact {contact}");
        }
        let s = (2.0 * 10.0 * delta - delta * delta).sqrt();
        let x = c + Vec3::new(s, 10.0 - delta, 0.0);
        // an arc that starts on the line at the right crossing touches it at its start, not
        // at the chord's midpoint further along it
        let theta = 90.0 - det::asin(s / 10.0).to_degrees();
        let arc = circle(&k, theta, 180.0, 10.0, false);
        let r = flat
            .intersect_with_ellipse::<i64>(
                &k,
                &flat_ivl,
                &arc,
                &arc.base().natural_interval(),
                1e-5,
                1e-5,
                None,
                None,
            )
            .expect("arc");
        let [sol] = r.solutions.as_slice() else {
            panic!("arc: one solution expected, {}", r.solutions.len());
        };
        let p = arc.base().evaluate_point(sol.start.parameters[1]).unwrap();
        assert!(p.distance(x) < 1e-6, "arc: {p:?} vs {x:?}");
        let d = Vec3::new(
            det::cos(3_f64.to_radians()),
            0.0,
            det::sin(3_f64.to_radians()),
        );
        let tilted = Line::from_points(x - 20.0 * d, x + 20.0 * d, 3);
        let r = a
            .intersect_with_line::<i64>(
                &k,
                &ivl,
                &tilted,
                &tilted.natural_interval(),
                1e-5,
                1e-5,
                None,
                None,
            )
            .expect("tilted");
        let [sol] = r.solutions.as_slice() else {
            panic!("one solution expected, {}", r.solutions.len());
        };
        let p = a.base().evaluate_point(sol.start.parameters[0]).unwrap();
        assert!(p.distance(x) < 1e-6, "{p:?} vs {x:?}");
    }

    #[test]
    fn optional_proof_circle_preserves_tables_and_fast_drop_below_a_period_bound() {
        use crate::geom::context::ProofWork;
        let ordinary_kernel = kernel();
        let ordinary = circle(&ordinary_kernel, 0.0, 360.0, 2.0, false);
        let mut query = kernel();
        // Less than MAX_PERIOD_SHIFTS: a normal circle must not prepay that cap.
        let work = ProofWork::new(250_000);
        query.context.set_proof_work(Some(work.clone()));
        let observed = circle(&query, 0.0, 360.0, 2.0, false);
        assert!(ordinary
            .base()
            .gw_nurb()
            .unwrap()
            .same_definition(observed.base().gw_nurb().unwrap()));
        assert_eq!(
            ordinary.polar_converter().angles(),
            observed.polar_converter().angles()
        );
        assert_eq!(
            ordinary.polar_converter().natural_knots(),
            observed.polar_converter().natural_knots()
        );
        assert_eq!(
            ordinary.polar_converter().exact_conversion(),
            observed.polar_converter().exact_conversion()
        );
        let interval = ordinary.base().natural_interval();
        let point = Point3::new(5.0, 2.0, 3.0);
        let plain = ordinary
            .drop_point_fast(
                &ordinary_kernel,
                &interval,
                SolverOperation::Minimize,
                point,
                None,
                1.0e-9,
                None,
                SolutionRequested::Single,
                None::<u64>,
            )
            .unwrap();
        let metered = observed
            .drop_point_fast(
                &query,
                &interval,
                SolverOperation::Minimize,
                point,
                None,
                1.0e-9,
                None,
                SolutionRequested::Single,
                None::<u64>,
            )
            .unwrap();
        assert_eq!(format!("{plain:?}"), format!("{metered:?}"));
        assert!(!work.is_disabled());
    }

    #[test]
    fn optional_proof_written_guess_is_not_returned_after_native_budget_declines() {
        use crate::geom::context::ProofWork;
        let ordinary = circle(&kernel(), 0.0, 360.0, 2.0, false);
        let query = || {
            let mut k = kernel();
            let work = ProofWork::new(192);
            k.context.set_proof_work(Some(work.clone()));
            (k, work)
        };
        let (first, work) = query();
        let mut written = None;
        let result = ordinary.polar.convert_to_nurbs_parameter_into(
            &first,
            &ordinary,
            0.0,
            0.0,
            &mut written,
        );
        assert!(matches!(result, Err(SolidError::OutOfFuel { .. })));
        assert!(
            written.is_some(),
            "the table wrote its seam guess before native evaluation declined"
        );
        assert!(work.is_disabled());
        let (second, work) = query();
        assert!(matches!(
            ordinary
                .polar
                .convert_to_nurbs_parameter_or_written(&second, &ordinary, 0.0, 0.0),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert!(work.is_disabled());
    }

    #[test]
    fn optional_proof_soft_setup_errors_do_not_continue_to_success_or_fallback() {
        use crate::geom::context::ProofWork;
        let source = circle(&kernel(), 0.0, 360.0, 2.0, false);
        let mut observed = source.clone_exact_bounded();
        let mut query = kernel();
        let work = ProofWork::new(100);
        query.context.set_proof_work(Some(work.clone()));
        assert!(matches!(
            observed.notify_post_edit(&query),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert!(work.is_disabled());
        let mut other = kernel();
        let work = ProofWork::new(100);
        other.context.set_proof_work(Some(work.clone()));
        let result = Ellipse::new(
            &other,
            source.position.origin(),
            source.position.x_axis(),
            source.position.y_axis(),
            source.step_interval(),
            source.radius_x,
            source.radius_y,
            &EllipseOptions {
                nurb: Some(source.base()),
                ..EllipseOptions::default()
            },
        );
        assert!(matches!(result, Err(SolidError::OutOfFuel { .. })));
        assert!(work.is_disabled());
        assert!(source.polar_converter().is_polar_conversion_possible());
    }

    #[test]
    fn a_declined_endpoint_restores_the_short_arc_step_domain_before_retry() {
        use crate::geom::context::ProofWork;
        let ordinary = kernel();
        let source = circle(&ordinary, -360.0, -270.0, 2.0, false);
        assert_eq!(source.base().gw_nurb().unwrap().knots().len(), 6);
        let original_domain = source.step_interval();
        let mut observed = source.clone_exact_bounded();
        let mut limited = kernel();
        // Owner64, quarter-circle setup64, six-knot scan/storage98*6+432, no
        // internal knot, then64 for the temporary-domain records. The first
        // Point header needs32 more, so it declines after full-turn installation.
        let work = ProofWork::new(64 + 64 + 98 * 6 + 432 + 64);
        limited.context.set_proof_work(Some(work.clone()));
        let mut actual = PolarConversion::default();
        let error = set_up_polar_conversion(&mut actual, &mut observed, &limited).unwrap_err();
        assert!(matches!(error, SolidError::OutOfFuel { .. }));
        assert!(work.is_disabled());
        assert_eq!(observed.step_interval(), original_domain);
        set_up_polar_conversion(&mut actual, &mut observed, &ordinary).unwrap();
        let mut reference = source.clone_exact_bounded();
        let mut expected = PolarConversion::default();
        set_up_polar_conversion(&mut expected, &mut reference, &ordinary).unwrap();
        assert_eq!(observed.step_interval(), original_domain);
        assert_eq!(actual.natural_knots, expected.natural_knots);
        assert_eq!(actual.angles, expected.angles);
        assert_eq!(actual.exact_conversion, expected.exact_conversion);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
