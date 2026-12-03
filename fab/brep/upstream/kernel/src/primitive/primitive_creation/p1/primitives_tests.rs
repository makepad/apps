
    use super::*;
    use crate::topology::topology_traverser::Marks;
    use crate::topology::{Face, ShellId};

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
