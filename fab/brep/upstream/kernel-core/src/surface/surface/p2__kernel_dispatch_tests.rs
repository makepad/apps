
    use super::*;
    use crate::curve::iso_curve::IsoCurve;
    use crate::surface::surface::p1::{evaluate_1st_derivatives, CsIntersectEnfo};
    use crate::topology::database_io::{FileType, MAX_READ_NESTING};

    #[test]
    fn analytic_evaluation_keeps_the_callers_context_and_class() {
        let k = &Kernel::default();
        let mut kernel = Kernel::default();
        kernel.tolerances.zone_tol_3d = 0.002;
        for cylinder in [false, true] {
            let cone = if cylinder {
                Cone::create_canonical_cylinder(&kernel, &Axis2Placement::IDENTITY, 2.0).unwrap()
            } else {
                Cone::create_canonical(
                    &kernel,
                    &Axis2Placement::IDENTITY,
                    2.0,
                    4.0,
                    3.0,
                    false,
                    true,
                )
                .unwrap()
            };
            let surface = Surface::from(cone.clone());
            assert_eq!(
                surface.type_code(),
                if cylinder { CYLINDER_TYPE } else { CONE_TYPE }
            );
            let uv = surface.natural_uv_domain_if_built().evaluate(0.25, 0.5);
            let expected = cone.evaluate_point(&kernel, uv).unwrap();
            assert_eq!(surface.evaluate_point(&kernel, uv).unwrap(), expected);
            assert_eq!(surface.copy(k).unwrap().type_code(), surface.type_code());
            assert!(matches!(
                surface.copy(k).unwrap().kind(),
                SurfaceKind::Cone(_)
            ));
            let mut lazy = SurfaceEval::with_uv(&kernel, Some(&surface), uv.x, uv.y);
            assert!(core::ptr::eq(lazy.kernel, core::ptr::from_ref(&kernel)));
            assert_eq!(lazy.pos().unwrap(), expected);
            let curve = Curve::from(Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 3));
            let callback = CsIntersectEnfo::new(&kernel, &curve, &surface, 1e-12);
            assert!(core::ptr::eq(callback.kernel, core::ptr::from_ref(&kernel)));
            let derivatives =
                evaluate_1st_derivatives(&kernel, &surface, uv, Side::Left, Side::Left).unwrap();
            assert_eq!(derivatives.0, expected);
            let iso = IsoCurve::from_surface(
                &kernel,
                surface.clone(),
                SurfParamType::U,
                uv.x,
                true,
                true,
            )
            .unwrap();
            assert_eq!(
                Curve::from(iso).evaluate_point(&kernel, uv.y).unwrap(),
                expected
            );
            // Part 9 builds the boundaries through the cone's own iso curves.
            assert!(surface
                .create_iso_boundaries(&kernel, SurfParamType::U, 0.0)
                .unwrap()
                .is_some());
            let step = StepSurface::new(surface, true).unwrap();
            let step_uv = Point2::new(90.0, 1.0);
            assert_eq!(
                step.evaluate_point(&kernel, step_uv).unwrap(),
                cone.evaluate_step_point(step_uv).unwrap()
            );
        }
    }

    #[test]
    fn evaluation_and_read_errors_keep_resource_bounds() {
        let kernel = Kernel::default();
        let cone = Cone::create_canonical(
            &kernel,
            &Axis2Placement::IDENTITY,
            2.0,
            4.0,
            3.0,
            false,
            false,
        )
        .unwrap();
        let mut surface = Surface::from(cone);
        assert!(surface
            .evaluate(
                &kernel,
                Point2::new(0.5, 0.5),
                usize::MAX,
                usize::MAX,
                EvaluateFlags::default()
            )
            .is_err());
        // Wrapper constructors refuse to nest past MAX_GEOMETRY_NESTING, so a
        // 70-deep chain cannot be built; the deepest buildable chains still
        // evaluate and copy without overflowing.
        let mut bounded = surface.clone();
        let mut levels = 0;
        loop {
            match CurveBoundedSurface::new(bounded.clone(), Vec::new(), Vec::new(), true) {
                Ok(b) => bounded = Surface::from(b),
                Err(e) => {
                    assert!(matches!(e, SolidError::InvalidInput { .. }));
                    break;
                }
            }
            levels += 1;
            assert!(levels <= MAX_GEOMETRY_NESTING);
        }
        let _ = bounded.evaluate_simple(
            &kernel,
            Point2::new(0.5, 0.5),
            0,
            0,
            EvaluateFlags::default(),
        );
        let mut levels = 0;
        loop {
            match StepSurface::new(surface.clone(), true) {
                Ok(s) => surface = Surface::from(s),
                Err(e) => {
                    assert!(matches!(e, SolidError::InvalidInput { .. }));
                    break;
                }
            }
            levels += 1;
            assert!(levels <= MAX_GEOMETRY_NESTING);
        }
        let _ = surface.evaluate_point(&kernel, Point2::new(0.5, 0.5));
        let _ = surface.evaluate_step_point(&kernel, Point2::new(0.5, 0.5));
        let _ = surface.copy(&kernel);
        let _ = surface.copy_and_add_analytics(&kernel);
        let mut reader = DatabaseReader::new();
        reader.open_for_read(b"2\n0\n0\n".to_vec(), FileType::Ascii);
        for _ in 0..128 {
            assert!(Surface::read_from_db(&kernel, CONE_TYPE, &mut reader, 30).is_err());
        }
        for _ in 0..MAX_READ_NESTING {
            reader.enter_nested("test").unwrap();
        }
        assert!(reader.enter_nested("test").is_err());
        for _ in 0..MAX_READ_NESTING {
            reader.leave_nested();
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
