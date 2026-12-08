
    use super::*;
    use crate::topology::topology_traverser::Marks;
    use crate::topology::{Face, ShellId};

    /// SolidCraft #20428: a horn torus (minor radius equal to the major radius) touches
    /// its axis at one point, a pole of its tube. Built with the tube's seam on the
    /// outer equator, that pole was an interior knot line of the face and the kernel's
    /// own check reported "Bad Internal Pole". With the tube starting at the axis the
    /// pole lies on the seam, and the body passes the check at every scale; its volume
    /// is the closed form `2 pi^2 R r^2`. The ring torus (2, 1) is unchanged and valid.
    #[test]
    fn a_horn_torus_passes_the_check_with_its_pole_on_the_seam() {
        use crate::topology::brep::validation::{check_brep, CheckLevel};
        for (major, minor) in [(2.0, 2.0), (1e5, 1e5), (1e-3, 1e-3), (2.0, 1.0)] {
            let k = &mut Kernel::default();
            let mut b = crate::primitive::api_primitives::create_torus(
                k,
                Vec3::new(0.0, 0.0, 0.0),
                major,
                minor,
            )
            .unwrap();
            assert_eq!(b.face_list().len(), 1, "{major} {minor}");
            for level in [CheckLevel::Level0, CheckLevel::Level2] {
                let check = check_brep(k, &mut b, level).unwrap();
                let failures: Vec<_> = check.failures().map(|r| r.name).collect();
                assert!(
                    failures.is_empty(),
                    "{major} {minor} {level:?}: {failures:?}"
                );
                assert_eq!(check.assert_valid, Some(true), "{major} {minor} {level:?}");
            }
            let volume =
                crate::mass::integrator::properties::brep_volume_default(k, &mut b, 1e-8).unwrap();
            let exact = 2.0 * std::f64::consts::PI * std::f64::consts::PI * major * minor * minor;
            assert!(
                (volume - exact).abs() <= 1e-6 * exact,
                "{major} {minor}: {volume} {exact}"
            );
        }
    }

    /// SolidCraft #11394's cubic, `shift` along x, as drawn or the other way round.
    fn near_straight_cubic(shift: f64, reversed: bool) -> Curve {
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::CPoint;
        let mut points = [
            (-69.446366, 2.808157),
            (-69.743002617, 2.828967043),
            (-70.039639304, 2.849776091),
            (-70.336276, 2.870585),
        ];
        if reversed {
            points.reverse();
        }
        let pw = points
            .into_iter()
            .map(|(x, y)| CPoint::from_point(Vec3::new(x + shift, y, 0.0)))
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(pw, 3, knots).unwrap(),
            3,
            false,
        ))
    }

    /// SolidCraft #11394: the arc test takes the issue's cubic for an arc where it lies; the
    /// sweep's own test does not, there or anywhere. Worked in exact arithmetic from the
    /// control points: the circle through the cubic's points at 0, 0.45 and 0.9 has radius
    /// 216985.5604 (drawn the other way round, 252422.8046), under the test's limit of the
    /// arc's length over `SM_EFF_ZERO_SQRT` (802887); the cubic's seven tested points are at
    /// most 4.72e-8 off it; and the zero there is `1e-9 (1 + 70.336276)`, 7.13e-8. 44 nearer
    /// the origin the zero is `1e-9 (1 + 26.336276)`, 2.73e-8, and the same cubic is no arc
    /// to the arc test either. The fitted radius carries the rounding of the points, a few
    /// ulps of 70 (6e-14), times `8 r² / chord²` (4.7e11 for the chord 0.892), so it is held
    /// to 0.05.
    #[test]
    fn a_polynomial_profile_curve_is_no_arc() {
        let k = Kernel::default();
        for (reversed, radius) in [(false, 216_985.560_4), (true, 252_422.804_6)] {
            let cubic = near_straight_cubic(0.0, reversed);
            let zero = arc_zero(&k, &cubic).unwrap();
            assert!((zero - 7.133_627_6e-8).abs() < 1e-20, "{zero:e}");
            let (_, fitted, start, end) = cubic.is_arc(&k, 8, zero).unwrap().expect("an arc");
            assert!((fitted - radius).abs() < 0.05, "{fitted} against {radius}");
            // the sweep it turns through, chord over radius: 4.1e-6 or 3.5e-6 rad
            let turn = (end - start).to_radians();
            assert!((turn - 0.892_097_003 / radius).abs() < 1e-9, "{turn:e} rad");
            assert!(profile_arc(&k, &cubic).unwrap().is_none());

            let nearer = near_straight_cubic(44.0, reversed);
            let zero = arc_zero(&k, &nearer).unwrap();
            assert!((zero - 2.733_627_6e-8).abs() < 1e-20, "{zero:e}");
            assert!(nearer.is_arc(&k, 8, zero).unwrap().is_none());
            assert!(profile_arc(&k, &nearer).unwrap().is_none());
        }
        // a circle's own rational quadratic is still its arc
        let frame = Axis2Placement::new(Vec3::ZERO, Vec3::X, Vec3::Y);
        let quarter = Curve::from(
            BSplineCurve::create_circle_segment(
                3,
                &frame,
                5.0,
                0.0,
                90.0,
                NurbCircleParam::Quadratic,
            )
            .unwrap(),
        );
        let (_, radius, start, end) = profile_arc(&k, &quarter).unwrap().expect("an arc");
        assert!((radius - 5.0).abs() < 1e-12 && (end - start - 90.0).abs() < 1e-9);
    }

    /// #18415 review: a circle's stored frame may be skewed (`set_canonical` keeps
    /// `|X·Y|` up to `SM_EFF_ZERO`), which moves the circle by about `r |X·Y|`. That skew
    /// is counted in the in-plane bound: a frame skewed by 1e-12 at radius 1000 (a move
    /// of about 1e-9) stays as it is under a zero of 1e-9, where its orthonormal twin,
    /// at the same tilt, is squared.
    #[test]
    fn square_to_sweep_counts_a_skewed_frame() {
        let k = Kernel::default();
        let r = 1000.0;
        let flat = Axis2Placement::new(Vec3::ZERO, Vec3::X, Vec3::Y);
        let interval = crate::geom::extent1d::Extent1d::from_min_max(0.0, 10.0);
        let curve = Curve::from(
            Ellipse::create_canonical_circle(&k, &flat, r, Some(&interval), None).unwrap(),
        );
        let skewed = Axis2Placement::from_stored(Vec3::ZERO, Vec3::X, Vec3::new(1e-12, 1.0, 1e-15));
        let square = Axis2Placement::from_stored(Vec3::ZERO, Vec3::X, Vec3::new(0.0, 1.0, 1e-15));
        assert_eq!(skewed.x_axis().dot(skewed.y_axis()), 1e-12);
        assert!(skewed.z_axis() != Vec3::Z && square.z_axis() != Vec3::Z);
        let mut kept = skewed;
        square_to_sweep(&mut kept, &curve, r, Vec3::Z, 1e-9).unwrap();
        assert_eq!(kept, skewed, "a skewed frame is squared");
        let mut squared = square;
        square_to_sweep(&mut squared, &curve, r, Vec3::Z, 1e-9).unwrap();
        assert_eq!(
            squared.z_axis(),
            Vec3::Z,
            "the orthonormal twin is not squared"
        );
    }

    fn plane_brep(angle: f64) -> Brep {
        let angle = angle.to_radians();
        let frame = Axis2Placement::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::new(0.0, det::cos(angle), det::sin(angle)),
        );
        let mut b = Brep::new();
        let mut face = Face::new(ShellId::from_index(0));
        face.uv_domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut plane = Plane::create_canonical(&frame).unwrap();
        plane.adjust_step_uv_domain(&face.uv_domain).unwrap();
        face.surface = Some(Surface::from(plane));
        b.add_face_record(face).unwrap();
        b
    }

    /// A cylinder too short to build fails with the `SM_ERR` it replaced, before any
    /// B-rep edit, with a typed reason.
    #[test]
    fn a_flat_cylinder_is_a_primitive_failure() {
        let mut k = Kernel::default();
        let mut brep = new_brep(&mut k).unwrap();
        let faces = crate::topology::brep::p1::num_faces(&brep);
        let error = PrimitiveCreation::new(None, 17, true)
            .create_cylinder(&mut k, &mut brep, 0.0, 1.0, &Axis2Placement::default())
            .unwrap_err();
        assert_eq!(
            error.operation(),
            "primitive::primitive_creation::p1::create_cylinder"
        );
        assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(
            error.primitive_failure(),
            Some(&PrimitiveFailure::HeightTooSmall {
                height: 0.0,
                minimum: EFF_ZERO
            })
        );
        assert_eq!(error.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(crate::topology::brep::p1::num_faces(&brep), faces);
    }

    /// A curve the analytic rotational sweep cannot revolve into one analytic face is
    /// refused by name, of class `InvalidInput`, with the `SM_ERR` it replaced, before any
    /// B-rep edit.
    #[test]
    fn the_analytic_sweep_refuses_curves_by_name() {
        use AnalyticSweepRefusal as R;
        let refusal = |curve: Curve| {
            let mut k = Kernel::default();
            let mut brep = new_brep(&mut k).unwrap();
            let error = analytic_rotational_sweep(&mut k, &mut brep, &curve, Vec3::ZERO, Vec3::Z)
                .unwrap_err();
            assert_eq!(error.operation(), ANALYTIC_SWEEP);
            assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
            assert_eq!(
                error.kind(),
                crate::error::ErrorKind::InvalidInput,
                "{error}"
            );
            assert_eq!(crate::topology::brep::p1::num_faces(&brep), 0);
            match error.primitive_failure() {
                Some(&PrimitiveFailure::AnalyticSweepRefused(r)) => r,
                other => panic!("{other:?}: {error}"),
            }
        };
        let line =
            |a: Vec3, b: Vec3| Curve::from(Line::create_line_segment(3, a, b, None).unwrap());
        assert_eq!(
            refusal(line(Vec3::ZERO, Vec3::new(0.0, 0.0, 2.0))),
            R::LineOnAxis
        );
        assert_eq!(
            refusal(line(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 1.0))),
            R::LineSkewToAxis
        );
        // arcs in the XZ plane about (5, 0, 0)
        let k = Kernel::default();
        let frame = Axis2Placement::new(Vec3::new(5.0, 0.0, 0.0), Vec3::X, Vec3::Z);
        let arc = |end: f64| {
            let interval = crate::geom::extent1d::Extent1d::from_min_max(0.0, end);
            Curve::from(
                Ellipse::create_canonical_circle(&k, &frame, 1.0, Some(&interval), None).unwrap(),
            )
        };
        match refusal(arc(90.0)) {
            R::ArcNotHalfOrFull { angle } => assert!((angle - 90.0).abs() < 1e-9, "{angle}"),
            other => panic!("{other:?}"),
        }
        match refusal(arc(180.0)) {
            R::HalfCircleEndOffAxis {
                distance,
                tolerance,
            } => assert!(
                (distance - 6.0).abs() < 1e-9 && distance > tolerance,
                "{distance}"
            ),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn failed_static_circle_geometry_reports_native_sm_err() {
        let frame = Axis2Placement::default();
        for radius in [-1.0, 0.0, EFF_ZERO * 0.5] {
            let error = circle_curve(radius, &frame).unwrap_err();
            assert_eq!(
                error.operation(),
                "primitive::primitive_creation::p1::create_circle"
            );
            assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
            assert_eq!(
                error.primitive_failure(),
                Some(&PrimitiveFailure::CircleNotMade)
            );
            assert!(error.cause().is_some(), "{error}");
        }
        let circle = circle_curve(0.5, &frame).unwrap();
        let point = circle
            .evaluate_point(circle.natural_interval().min())
            .unwrap();
        assert_eq!(point, Vec3::new(0.5, 0.0, 0.0));
    }

    /// A face of either operand without a surface is the caller's input: it is refused by
    /// name, of class `InvalidInput`, with the `SM_ERR_NULL_POINTER` it replaced.
    #[test]
    fn boolean_2d_refuses_a_face_without_a_surface() {
        for in_a in [true, false] {
            let mut k = Kernel::default();
            let mut records = crate::topology::topology::NotifyRecords::new();
            let mut attributes = crate::geom::attribute::AttributeStore::default();
            let mut notifications = NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: None,
                key_of: &|_| unreachable!("the check stops before topology edits"),
            };
            let mut a = plane_brep(0.0);
            let mut b = plane_brep(0.0);
            let bare = if in_a { &mut a } else { &mut b };
            let face = bare.face_list()[0];
            bare.face_mut(face).unwrap().surface = None;
            let error = PrimitiveCreation::new(None, 17, true)
                .boolean_2d(
                    &mut k,
                    &mut a,
                    &mut b,
                    Boolean2d::Union,
                    &mut None,
                    (&mut Marks::default(), &mut Marks::default()),
                    &mut notifications,
                )
                .unwrap_err();
            assert_eq!(error.operation(), BOOLEAN_2D);
            assert_eq!(
                error.primitive_failure(),
                Some(&PrimitiveFailure::FaceWithoutSurface),
                "{error}"
            );
            assert_eq!(
                error.upstream_status(),
                Some(crate::error::SM_ERR_NULL_POINTER)
            );
            assert_eq!(error.kind(), crate::error::ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn boolean_2d_covers_plane_domains_before_intersection() {
        let mut k = Kernel::default();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = crate::geom::attribute::AttributeStore::default();
        let mut notifications = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &|_| unreachable!("validation stops before topology edits"),
        };
        let mut a = plane_brep(0.0);
        let mut b = plane_brep(0.0);
        let fa = a.face_list()[0];
        let fb = b.face_list()[0];
        let domain = Extent2d::from_bounds(-2.0, -3.0, 4.0, 5.0);
        b.face_mut(fb).unwrap().uv_domain = domain;
        b.face_mut(fb)
            .unwrap()
            .surface
            .as_mut()
            .unwrap()
            .adjust_step_uv_domain(&k, &domain)
            .unwrap();
        let mut marks_a = Marks::default();
        let mut marks_b = Marks::default();
        let error = PrimitiveCreation::new(None, 17, true)
            .boolean_2d(
                &mut k,
                &mut a,
                &mut b,
                Boolean2d::Union,
                &mut None,
                (&mut marks_a, &mut marks_b),
                &mut notifications,
            )
            .unwrap_err();
        // past IntersectInsertRelate: copying B's unrelated face needs its face use,
        // which the bare fixture face record lacks
        assert!(
            matches!(
                error,
                SolidError::InvalidInput {
                    operation: "topology::face::p2",
                    ..
                }
            ),
            "{error:?}"
        );
        let covered_a = a
            .face(fa)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .natural_uv_domain_if_built();
        let covered_b = b
            .face(fb)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .natural_uv_domain_if_built();
        assert!(covered_a.min().x <= -2.0 && covered_a.min().y <= -3.0);
        assert!(covered_a.max().x >= 4.0 && covered_a.max().y >= 5.0);
        assert_eq!(covered_a, covered_b);
    }

    #[test]
    fn boolean_2d_uses_vector_default_parallel_tolerance_and_restores_state() {
        for (angle, invalid) in [
            (0.0, false),
            (0.00005, false),
            (0.0002, true),
            (0.01, true),
            (180.0, false),
        ] {
            let mut k = Kernel::default();
            let mut records = crate::topology::topology::NotifyRecords::new();
            let mut attributes = crate::geom::attribute::AttributeStore::default();
            let mut notifications = NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: None,
                key_of: &|_| unreachable!("validation stops before topology edits"),
            };
            let mut a = plane_brep(0.0);
            let mut b = plane_brep(angle);
            b.set_editing_enabled(true);
            let mut output = Some(Brep::new());
            let mut marks_a = Marks::default();
            let mut marks_b = Marks::default();
            let error = PrimitiveCreation::new(None, 17, true)
                .boolean_2d(
                    &mut k,
                    &mut a,
                    &mut b,
                    Boolean2d::Union,
                    &mut output,
                    (&mut marks_a, &mut marks_b),
                    &mut notifications,
                )
                .unwrap_err();
            // a coplanar pair goes on through IntersectInsertRelate and stops copying
            // B's bare face record (no face use); the others fail the coplanar check
            let expected = if invalid {
                "primitive::primitive_creation::p1::boolean_2d"
            } else {
                "topology::face::p2"
            };
            assert!(
                matches!(error, SolidError::InvalidInput { operation, .. } if operation == expected),
                "{angle}: {error}"
            );
            assert!(!a.editing_enabled());
            assert!(b.editing_enabled());
            assert!(!k.context.doing_boolean());
            assert!(output.is_some());
            assert!(a
                .face_list()
                .iter()
                .all(|f| a.face(*f).unwrap().surface.is_some()));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
