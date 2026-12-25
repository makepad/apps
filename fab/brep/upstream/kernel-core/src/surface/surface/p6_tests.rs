
    use super::*;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as NlSurface;
    use crate::surface::plane::Plane;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Obj(u8);

    impl SolutionObject for Obj {
        fn kind(&self) -> crate::geom::solution_array::ObjectKind {
            crate::geom::solution_array::ObjectKind::Surface
        }
        fn natural_uv_domain(&self) -> Option<Extent2d> {
            Some(Extent2d::from_points(
                Point2::new(0.0, 0.0),
                Point2::new(1.0, 1.0),
            ))
        }
    }

    fn plane() -> Surface {
        Surface::from(Plane::from_normal(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ))
    }

    /// A bicubic patch with a kink-free interior knot in each direction.
    fn bspline() -> Surface {
        let net = (0..5)
            .map(|i| {
                (0..4)
                    .map(|j| {
                        let x = f64::from(i);
                        let y = f64::from(j);
                        CPoint::new(x, y, 0.1 * x * y, NOW)
                    })
                    .collect()
            })
            .collect();
        let nl = NlSurface::new(
            net,
            3,
            3,
            vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_nurb(nl, false))
    }

    #[test]
    fn continuities_of_smooth_bspline() {
        let k = Kernel::default();
        let s = bspline();
        let (min, conts) = s.calculate_continuities(&k, SurfParamType::U).unwrap();
        assert_eq!(conts.len(), 3);
        assert_eq!(conts[0], ContinuityType::Discontinuous);
        assert_eq!(conts[2], ContinuityType::Discontinuous);
        assert!(code(min) >= code(ContinuityType::G1));
    }

    #[test]
    fn plane_trim_loop_has_four_sides() {
        let k = Kernel::default();
        let s = plane();
        let dom = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(2.0, 1.0));
        let loop_u = s
            .create_natural_uv_trim_curves(&k, &dom, SurfParamType::U, false)
            .unwrap();
        assert_eq!(loop_u.curves_3d.len(), 4);
        assert_eq!(
            loop_u.orients,
            vec![
                OrientType::Opposite,
                OrientType::Same,
                OrientType::Same,
                OrientType::Opposite
            ]
        );
        let loop_v = s
            .create_natural_uv_trim_curves(&k, &dom, SurfParamType::V, true)
            .unwrap();
        assert_eq!(
            loop_v.orients,
            vec![
                OrientType::Same,
                OrientType::Same,
                OrientType::Opposite,
                OrientType::Opposite
            ]
        );
    }

    #[test]
    fn point_solution_is_degenerate() {
        let s = plane();
        let c = Curve::from(
            Line::create_line_segment(3, Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), None)
                .unwrap(),
        );
        let mut sol: Solution<Obj> = Solution::new();
        sol.solution_type = SolutionType::SingleValue;
        let (degenerate, point) = s
            .classify_intersecting_range_solution(&Kernel::default(), &c, &sol)
            .unwrap();
        assert!(degenerate);
        assert!(point.is_none());
    }

    #[test]
    fn plane_pairs_with_distinct_points_differ() {
        let k = Kernel::default();
        let s1 = plane();
        let s2 = plane();
        let mut base = crate::geom::global_solver::GlobalSolver::new();
        base.tolerance_3d = 1e-6;
        let solver = SsGlobalSolver {
            base,
            surface1: Some(&s1),
            surface2: Some(&s2),
            uv_domain1: s1.natural_uv_domain_if_built(),
            uv_domain2: s2.natural_uv_domain_if_built(),
            kernel: &k,
            caches: [None, None],
            face_queries: None,
            operands: None,
        };
        let mk = |a: f64| {
            let mut s: Solution<Obj> = Solution::new();
            s.solution_type = SolutionType::SingleValue;
            s.num_variables = 4;
            s.num_objects = 2;
            s.objects[0] = Some(Obj(0));
            s.objects[1] = Some(Obj(1));
            s.start.parameters[0] = a;
            s.start.parameters[1] = a;
            s.start.parameters[2] = a;
            s.start.parameters[3] = a;
            s
        };
        let (t, p) = solver.solutions_identical(&k, &mk(0.1), &mk(0.9)).unwrap();
        assert_eq!(t, SolutionPairType::DiffParameters);
        assert!(p.is_none());
    }

    #[test]
    fn sample_values_rejects_base_curve_types() {
        let s = plane();
        let c = Curve::from(
            Line::create_line_segment(3, Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), None)
                .unwrap(),
        );
        let d = DerivSurfDefinition {
            tangency_type: TangencyType::AlongVector,
            ..DerivSurfDefinition::default()
        };
        let e = d
            .sample_values(
                &Kernel::default(),
                &s,
                &c,
                &c.natural_interval(),
                SampleOptions {
                    off_to_the_right: true,
                    start_at_boundary: true,
                    ..SampleOptions::default()
                },
            )
            .unwrap_err();
        assert!(!e.is_unported());
    }

    #[test]
    fn sample_status_retains_native_zero_filled_tail() {
        let k = Kernel::default();
        let surface = plane();
        let boundary =
            Curve::from(Line::create_line_segment(3, Vec3::ZERO, Vec3::X, None).unwrap());
        let options = SampleOptions {
            off_to_the_right: true,
            start_at_boundary: true,
            want_higher: [true, true],
        };
        // Touch the boundary at the first, an interior, or the last sample.
        for fail_at in [0, 2, 4] {
            let t = f64::from(fail_at) / 4.0;
            let reference = Curve::from(
                Line::create_line_segment(
                    3,
                    Vec3::new(0.0, -t, 0.0),
                    Vec3::new(1.0, 1.0 - t, 0.0),
                    None,
                )
                .unwrap(),
            );
            let def = DerivSurfDefinition {
                num_samples: 4,
                tangency_type: TangencyType::DirToReferenceCurve,
                tangent_reference: Some(&reference),
                ..Default::default()
            };
            let (values, status) = def
                .sample_values_with_status(
                    &k,
                    &surface,
                    &boundary,
                    &boundary.natural_interval(),
                    options,
                )
                .unwrap();
            assert!(status.is_err());
            assert!(
                def.sample_values(
                    &k,
                    &surface,
                    &boundary,
                    &boundary.natural_interval(),
                    options,
                )
                .is_err(),
                "public sampler must still report failure"
            );
            assert_eq!(values.params.len(), 5);
            assert_eq!(values.positions.len(), 5);
            assert_eq!(values.first_derivs.len(), 5);
            let second = values.second_derivs.as_ref().unwrap();
            let third = values.third_derivs.as_ref().unwrap();
            assert_eq!((second.len(), third.len()), (5, 5));
            for i in 0..5 {
                if i <= fail_at as usize {
                    assert_eq!(values.params[i], i as f64 / 4.0);
                } else {
                    assert_eq!(values.params[i], 0.0);
                }
                if i < fail_at as usize {
                    assert_eq!(values.positions[i], Vec3::new(i as f64 / 4.0, 0.0, 0.0));
                    assert!(values.first_derivs[i].length_squared() > 0.0);
                } else {
                    assert_eq!(values.positions[i], Vec3::ZERO);
                    assert_eq!(values.first_derivs[i], Vec3::ZERO);
                }
                assert_eq!(second[i], Vec3::ZERO);
                assert_eq!(third[i], Vec3::ZERO);
            }
        }
    }

    #[test]
    fn boundary_sample_count_is_bounded_before_padding() {
        let surface = plane();
        let boundary =
            Curve::from(Line::create_line_segment(3, Vec3::ZERO, Vec3::X, None).unwrap());
        for num_samples in [MAX_BOUNDARY_SAMPLES + 1, u64::MAX] {
            let def = DerivSurfDefinition {
                num_samples,
                ..Default::default()
            };
            assert!(matches!(
                def.sample_values(
                    &Kernel::default(),
                    &surface,
                    &boundary,
                    &boundary.natural_interval(),
                    SampleOptions::default()
                ),
                Err(SolidError::InvalidInput {
                    reason: "too many boundary samples",
                    ..
                })
            ));
        }
    }

    #[test]
    fn singular_end_prefers_shared_domain_end() {
        let all = Extent1d::from_min_max(0.0, 1.0);
        assert_eq!(
            singular_end(&Extent1d::from_min_max(0.0, 0.5), &all, 0.4),
            0.0
        );
        assert_eq!(
            singular_end(&Extent1d::from_min_max(0.5, 1.0), &all, 0.6),
            1.0
        );
        assert_eq!(
            singular_end(&Extent1d::from_min_max(0.2, 0.6), &all, 0.5),
            0.6
        );
    }

    /// The continuity and sampling failures keep the operation, status, kind and entity of the bare
    /// `Upstream` statuses they replace (a sample).
    #[test]
    fn typed_surface_failures_keep_their_upstream_answers() {
        use crate::error::surface::{SolveInput, SurfaceFailure};
        use crate::error::ErrorKind;
        let samples: [(&'static str, SurfaceFailure, i32, ErrorKind); 4] = [
            (
                OP_CONT,
                SurfaceFailure::TooFewUniqueKnots,
                crate::error::SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                OP_SAMPLE,
                SurfaceFailure::InputNotGiven {
                    what: SolveInput::TangentReference,
                },
                crate::error::SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                OP_CS_INTERSECT,
                SurfaceFailure::Defect {
                    why: "the local solver returned fewer than three values",
                },
                crate::error::SM_ERR,
                ErrorKind::StageFailed,
            ),
            (
                OP_SAMPLE,
                SurfaceFailure::UnsupportedTangencyType,
                crate::error::SM_ERR,
                ErrorKind::Unsupported,
            ),
        ];
        for (operation, failure, code, kind) in samples {
            let typed = SolidError::surface(operation, failure);
            let before = SolidError::Upstream {
                operation,
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{typed:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{typed:?}");
            assert_eq!(typed.kind(), kind, "{typed:?}");
            assert_eq!(typed.operation(), before.operation(), "{typed:?}");
            assert_eq!(typed.entity(), None, "{typed:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
            assert_eq!(typed.surface_failure(), Some(&failure));
        }
    }

    /// The roof `S(u, v) = (2u, v, 1 - |2u - 1|)`: degree 1, a C0 crease at u = 1/2.
    fn roof() -> Surface {
        let row = |x: f64, z: f64| vec![CPoint::new(x, 0.0, z, 1.0), CPoint::new(x, 1.0, z, 1.0)];
        Surface::from(
            BSplineSurface::from_data(
                2,
                1,
                1,
                1,
                4,
                3,
                &[row(0.0, 0.0), row(1.0, 1.0), row(2.0, 0.0)],
                &[0.0, 0.0, 0.5, 1.0, 1.0],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        )
    }

    /// [`Surface::continuities`] is `CalculateContinuities` in U and in V, the arrays a
    /// cache's tree build stores, and the same answer from every route: computed fresh,
    /// from the memo, through an evaluation copy (which shares the memo), after a copy
    /// constructor or an edit (which start their own), and during a Boolean operation,
    /// while a cache of the surface made then has no tree and empty arrays (#20054).
    #[test]
    fn continuities_are_a_function_of_the_surface() {
        use crate::surface::surface::p1::get_surface_cache;
        let mut k = Kernel::default();
        let s = roof();
        let want = SurfaceContinuities {
            u: s.calculate_continuities(&k, SurfParamType::U).unwrap().1,
            v: s.calculate_continuities(&k, SurfParamType::V).unwrap().1,
        };
        assert_eq!(
            want.u,
            [
                ContinuityType::Discontinuous,
                ContinuityType::C0,
                ContinuityType::Discontinuous
            ]
        );
        let first = s.continuities(&k).unwrap();
        assert_eq!(*first, want);
        // a second request is the memo's (the same arrays, not computed again)
        assert!(Arc::ptr_eq(&first, &s.continuities(&k).unwrap()));
        let copy = s.clone_for_evaluation().unwrap();
        assert!(Arc::ptr_eq(&first, &copy.continuities(&k).unwrap()));
        assert_eq!(*s.clone().continuities(&k).unwrap(), want);

        // a cache whose tree is built stores them; one made without tree has none, and
        // the surface's answer is unchanged
        let built = get_surface_cache::<()>(&k, &s, None).unwrap();
        assert!(built.tree().is_some());
        assert_eq!(built.u_continuities(), want.u.as_slice());
        assert_eq!(built.v_continuities(), want.v.as_slice());
        k.context.set_doing_boolean(true);
        let fresh = roof();
        let unbuilt = get_surface_cache::<()>(&k, &fresh, None).unwrap();
        assert!(unbuilt.tree().is_none());
        assert!(unbuilt.u_continuities().is_empty() && unbuilt.v_continuities().is_empty());
        assert_eq!(*fresh.continuities(&k).unwrap(), want);

        // an edit starts a memo of its own: a reversed roof's arrays are its own
        k.context.set_doing_boolean(false);
        let mut edited = s.clone_for_evaluation().unwrap();
        edited.detach_for_edit();
        edited.reverse(&k, SurfParamType::V).unwrap();
        let after = edited.continuities(&k).unwrap();
        assert!(!Arc::ptr_eq(&first, &after));
        assert_eq!(*after, want);
        assert!(Arc::ptr_eq(&first, &s.continuities(&k).unwrap()));
    }

    /// solidcraft#27976: a circle in plane `x = -8.0` dipping 0.002 mm past the crest
    /// (`x = -7.998`) of a radius-7 Z-cylinder has two shallow crossings straddling a
    /// stationary penetration extremum where `C'(t) · n == 0`. Starting `local_curve_intersect`
    /// right at that saddle point escapes it via `saddle_crossing_seeds` and converges to a
    /// real crossing; a circle stopping 0.008 mm outside the crest (`x = -7.99`, `h · h'' > 0`)
    /// still returns `None`.
    #[test]
    fn local_curve_intersect_escapes_shallow_penetration_saddle() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        use crate::surface::cone::Cone;

        let k = Kernel::default();
        let cyl = Surface::from(Cone::new_cylinder_bounded(
            Point3::new(-14.998, -25.812, -51.0),
            Vec3::X,
            Vec3::Y,
            7.0,
            -20.0,
            20.0,
            102.0,
            false,
            false,
            false,
        ));
        let domain = cyl.natural_uv_domain_with_nurb(&k).unwrap();
        let full = Extent1d::from_min_max(0.0, 360.0);
        let mk_circle = |x: f64| {
            Curve::from(
                Ellipse::new_circle(
                    &k,
                    Point3::new(x, -19.99, 25.0),
                    -Vec3::Y,
                    Vec3::Z,
                    full,
                    9.0,
                    &EllipseOptions::default(),
                )
                .unwrap(),
            )
        };

        // At y = -25.812 (the cylinder crest) on the lower half (z ≈ 18.138), the circle's
        // tangent lies in x = const, orthogonal to the cylinder normal +X.
        let dy = -25.812 - (-19.99); // -5.822
        let dz = -(9.0_f64 * 9.0 - dy * dy).sqrt();
        let c_in = mk_circle(-8.0);
        let nat = c_in.natural_interval();
        let angle = crate::math::det::atan2(dz, -dy).rem_euclid(2.0 * PI);
        let t_guess = nat.evaluate(angle / (2.0 * PI));
        let t_saddle = c_in
            .local_point_solve::<()>(
                &k,
                &nat,
                SolverOperation::Minimize,
                Point3::new(-8.0, -25.812, 25.0 + dz),
                &PointSolveOptions::default(),
                t_guess,
            )
            .unwrap()
            .1
            .start
            .param(0)
            .unwrap();
        let half_leaf = 0.05 * (nat.max() - nat.min());
        let interval = Extent1d::from_min_max(
            (t_saddle - half_leaf).max(nat.min()),
            (t_saddle + half_leaf).min(nat.max()),
        );
        let uv_saddle = cyl
            .local_point_solve::<()>(
                &k,
                &domain,
                SolverOperation::Minimize,
                Point3::new(-7.998, -25.812, 25.0 + dz),
                domain.evaluate(0.5, 0.5),
            )
            .unwrap()
            .solution
            .start;
        let uv_guess = Point2::new(uv_saddle.param(0).unwrap(), uv_saddle.param(1).unwrap());

        // Dipping 0.002 mm inside the cylinder: escapes the saddle to an exact crossing.
        let hit = cyl
            .local_curve_intersect(&k, &domain, &c_in, &interval, 1e-5, uv_guess, t_saddle)
            .unwrap()
            .expect("shallow 0.002 mm dip must escape the saddle and find a crossing");
        assert!(hit.deviation < 1e-10, "deviation={}", hit.deviation);
        let p = c_in.evaluate_point(&k, hit.t).unwrap();
        let r_cyl = (crate::math::det::hypot(p.x + 14.998, p.y + 25.812) - 7.0).abs();
        assert!(r_cyl < 1e-9, "crossing must lie on cylinder: r_err={r_cyl}");

        // Stopping 0.008 mm outside the cylinder: genuine minimum (`h * h'' > 0`), no crossing.
        let c_out = mk_circle(-7.99);
        let miss = cyl
            .local_curve_intersect(&k, &domain, &c_out, &interval, 1e-5, uv_guess, t_saddle)
            .unwrap();
        assert!(
            miss.is_none(),
            "0.008 mm clearance must not report a crossing: {miss:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
