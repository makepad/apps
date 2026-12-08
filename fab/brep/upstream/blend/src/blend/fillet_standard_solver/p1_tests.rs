
    use super::*;
    use crate::math::det;

    /// Fork 66b02de (the rail end-span knots: `SER( pRail2->InsertOneKnot(..) )`): the
    /// second rail runs over another parameter range, so the first rail's span middle
    /// is not inside it. Upstream drops the failed insertion and the rails go on out of
    /// step; the error is returned (WR-661).
    #[test]
    fn end_span_knots_return_a_failed_insertion() {
        let rails = || {
            let r1 = BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X).unwrap();
            let mut r2 = BSplineCurve::create_line_segment(3, Vec3::Y, Vec3::X + Vec3::Y).unwrap();
            r2.edit_parameterization(&Extent1d::from_min_max(10.0, 11.0))
                .unwrap();
            (r1, r2)
        };
        let (mut r1, mut r2) = rails();
        let expected = r2.clone().insert_one_knot(0.5, 1).unwrap_err();
        assert_eq!(
            insert_end_span_knots(&mut r1, &mut r2, "test").unwrap_err(),
            expected
        );
    }

    /// A closed skin over a ring whose rails close C1 (the section's end legs are equal), its
    /// interior column at `v = 1/2` with its first interior point moved off by `off`: six rows,
    /// cubic in `u` on equal end spans, three columns.
    fn closed_ring(off: f64) -> BSplineSurface {
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let ring = [
            (0.0, 0.0),
            (1.0, 0.0),
            (2.0, 5.0),
            (-2.0, 5.0),
            (-1.0, 0.0),
            (0.0, 0.0),
        ];
        let net = ring
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| {
                (0..3)
                    .map(|j| {
                        let lift = if i == 1 && j == 1 { off } else { 0.0 };
                        CPoint::new(x, y + lift, f64::from(j), NOW)
                    })
                    .collect()
            })
            .collect();
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 1.0, 1.0, 1.0];
        let v = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        BSplineSurface::from_gw_nurb(&NurbSurface::new(net, 3, 2, u, v).expect("net"))
    }

    fn net_of(s: &BSplineSurface) -> Vec<(Point3, f64)> {
        let form = ControlPointForm::HomogeneousRational;
        (0..6)
            .flat_map(|i| (0..3).map(move |j| (i, j)))
            .map(|(i, j)| s.control_point(form, i, j).expect("point"))
            .collect()
    }

    /// WR-20446: a closed skin whose interior is far from C1 across its seam (the edit would
    /// move it far past the fit tolerance) is left exactly as it was; one off by 1e-7 is made
    /// C1 there, its rails untouched; one off by 3e-5 moves a control point 1.5e-5, past the
    /// 1e-5 tolerance, but the surface by less, so it is made C1 too.
    #[test]
    fn closed_seam_rows_are_equalised_only_within_the_fit_tolerance() {
        let k = Kernel::default();
        let far = closed_ring(1.0);
        let kept = equalise_closed_seam_rows(&k, far.clone(), 1e-5, "test").expect("kept");
        assert_eq!(net_of(&kept), net_of(&far));

        let near = closed_ring(1e-7);
        let made = equalise_closed_seam_rows(&k, near.clone(), 1e-5, "test").expect("made");
        let form = ControlPointForm::EuclideanRational;
        let pt = |s: &BSplineSurface, i, j| s.control_point(form, i, j).expect("point").0;
        let start = pt(&made, 1, 1) - pt(&made, 0, 1);
        let end = pt(&made, 5, 1) - pt(&made, 4, 1);
        assert!((start - end).length() <= 1e-15, "{start:?} {end:?}");
        for j in [0, 2] {
            for i in 0..6 {
                assert_eq!(pt(&made, i, j), pt(&near, i, j));
            }
        }

        let past = closed_ring(3e-5);
        let made = equalise_closed_seam_rows(&k, past.clone(), 1e-5, "test").expect("made");
        let moved = (pt(&made, 1, 1) - pt(&past, 1, 1)).length();
        let (knots, _) = past.knots(SurfParamType::U, None).expect("knots");
        let surface = seam_edit_moves(&k, &past, &made, &knots, 3).expect("moves");
        eprintln!("closed ring 3e-5: control move {moved:e}, surface move {surface:e}");
        assert!(moved > 1e-5 && surface < 1e-5, "{moved:e} {surface:e}");
        let start = pt(&made, 1, 1) - pt(&made, 0, 1);
        let end = pt(&made, 5, 1) - pt(&made, 4, 1);
        assert!((start - end).length() <= 1e-15, "{start:?} {end:?}");
    }

    use crate::blend::fillet_solver::p1::OffsetSurfaceSlot;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};

    fn line(a: Point3, b: Point3) -> BSplineCurve {
        let pw = vec![
            CPoint::new(a.x, a.y, a.z, NOW),
            CPoint::new(b.x, b.y, b.z, NOW),
        ];
        BSplineCurve::from_nurb(
            NurbCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).expect("curve"),
            3,
            false,
        )
    }

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    fn plane_surface(z: f64) -> Surface {
        Surface::from(
            BSplineSurface::create_bilinear_surface(
                p(0.0, 0.0, z),
                p(1.0, 0.0, z),
                p(0.0, 1.0, z),
                p(1.0, 1.0, z),
            )
            .expect("bilinear"),
        )
    }

    fn cr() -> ConstantRadiusFs {
        cr_in(&mut FilletBrep::new(), FilletSolverId(0))
    }

    fn cr_in(pseudo: &mut FilletBrep, id: FilletSolverId) -> ConstantRadiusFs {
        ConstantRadiusFs::from_surfaces(
            &Kernel::default(),
            pseudo,
            id,
            1e-6,
            0.5,
            0.03,
            [1.0, 2.0],
            [
                (plane_surface(0.0), SurfaceId::Free(0)),
                (plane_surface(1.0), SurfaceId::Free(1)),
            ],
            [true, false],
        )
        .expect("constant radius solver")
    }

    #[test]
    fn constant_radius_from_surfaces_finishes_construction() {
        let mut pseudo = FilletBrep::new();
        let fs = cr_in(&mut pseudo, FilletSolverId(3));
        // the SmFilletSolver constructor's geometry, with copies of both offsets
        assert_eq!(fs.solver.fillet_geoms.len(), 1);
        let fg = pseudo.geom(fs.solver.fillet_geoms[0]).expect("geometry");
        assert_eq!(fg.fillet_solver(), Some(FilletSolverId(3)));
        for (rail, d) in [(0, 1.0), (1, -2.0)] {
            let off = fg
                .offset_surface(rail, None)
                .expect("own offset")
                .expect("offset copy");
            assert_eq!(off.offset_distance(), d);
            assert!(off.surface.allow_extension());
        }
    }

    #[test]
    fn constant_radius_from_surfaces_offsets_by_oriented_radius() {
        let mut fs = cr();
        assert_eq!(fs.solver.orientations, [1.0, -1.0]);
        assert_eq!(fs.surface(0).expect("s0").offset_distance(), 1.0);
        assert_eq!(fs.surface(1).expect("s1").offset_distance(), -2.0);
        assert!(fs.surface(1).expect("s1").surface.allow_extension());
        assert_eq!(fs.jacobian_size(), 4);
        assert!(!fs.offset_radii_can_change());
        fs.solver.surfaces[0]
            .as_mut()
            .expect("s0")
            .surface
            .set_offset_distance(7.0);
        let r = fs.setup_offset_values(&TsectPnt::new()).expect("setup");
        assert_eq!(r, 1.0);
        assert_eq!(fs.surface(0).expect("s0").offset_distance(), 1.0);
        // the radii times the orientations, whatever the surfaces' distances hold
        fs.solver.set_surfaces_to_zero_offset().expect("zero");
        assert_eq!(fs.oriented_offsets().expect("offsets"), [1.0, -2.0]);
        assert!(constant_radius_is_kind_of(CONSTANT_RADIUS_FS_TYPE));
        assert!(constant_radius_is_kind_of(FILLET_SOLVER_TYPE));
        assert!(!constant_radius_is_kind_of(CONSTANT_DISTANCE_FS_TYPE));
    }

    #[test]
    fn constant_radius_jacobian_of_parallel_planes() {
        let k = &Kernel::default();
        let mut fs = cr();
        let (mut ne, mut np) = (0, 0);
        let mut offs = [0, 0];
        let mut f = vec![0.0; 3];
        let r = fs.load_jacobian(
            k,
            &mut ne,
            &mut np,
            0,
            [None, None],
            &mut offs,
            &[0.5; 4],
            &mut f,
            None,
        );
        // z = 0 offset by 1, z = 1 offset by -2: F - G = (0, 0, 2)
        assert!(!r.expect("jacobian"));
        assert_eq!((ne, np), (3, 4));
        assert_eq!(offs, [0, 2]);
        assert_eq!(f, vec![0.0, 0.0, 2.0]);
    }

    fn cd() -> ConstantDistanceFs {
        let k = Kernel::default();
        let mut solver = FilletSolver::new(1e-6, 0.5, 0.03);
        solver.surfaces = [
            Some(OffsetSurfaceSlot {
                key: 0,
                surface: OffsetSurface::new(
                    &k,
                    0.0,
                    plane_surface(0.0),
                    SurfaceId::Free(0),
                    SS_UNKNOWN,
                )
                .expect("offset"),
            }),
            Some(OffsetSurfaceSlot {
                key: 1,
                surface: OffsetSurface::new(
                    &k,
                    0.0,
                    plane_surface(1.0),
                    SurfaceId::Free(1),
                    SS_UNKNOWN,
                )
                .expect("offset"),
            }),
        ];
        solver.orientations = [1.0, -1.0];
        ConstantDistanceFs {
            solver,
            distance: 2.0,
        }
    }

    #[test]
    fn constant_distance_setup_and_initial_values() {
        let mut fs = cd();
        let mut t = TsectPnt::new();
        t.user_doubles[0] = 0.75;
        assert_eq!(fs.setup_offset_values(&t).expect("setup"), 0.75);
        assert_eq!(fs.solver.rail(1).expect("s1").offset_distance(), -0.75);

        let k = Kernel::default();
        let mut s1 = fs.solver.rail(0).expect("s0").clone();
        let mut ivls = ExtentNd::new(4);
        let mut per = vec![true];
        let mut guess = vec![0.1, 0.2];
        let v = fs
            .load_initial_values(
                &k,
                None,
                false,
                0,
                InitialSurface::Other(&mut s1),
                0,
                1,
                &mut ivls,
                &mut per,
                &mut guess,
            )
            .expect("init");
        assert_eq!(v.surface2_rail, None);
        assert_eq!(v.surface2_index, 1);
        let ivl = ivls.get(3).expect("ivl");
        assert_eq!((ivl.min(), ivl.max()), (0.0, 20.0));
        assert_eq!(per, vec![true, false]);
        let r = 2.0 * 2.0_f64.sqrt() / 2.0;
        assert_eq!(guess, vec![0.1, 0.2, r]);
        assert_eq!(fs.solver.rail(0).expect("s0").offset_distance(), r);

        // out of range interval index: upstream writes past rIntervals
        let r = fs.load_initial_values(
            &k,
            None,
            false,
            0,
            InitialSurface::Other(&mut s1),
            0,
            3,
            &mut ivls,
            &mut per,
            &mut guess,
        );
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));

        // the guess on the other plane (a global point solve on its offset) is below
        // the first guess
        let mut ivls = ExtentNd::new(8);
        let mut per = vec![];
        let mut guess = vec![0.1, 0.2];
        let v = fs
            .load_initial_values(
                &k,
                None,
                true,
                0,
                InitialSurface::Rail(0),
                0,
                0,
                &mut ivls,
                &mut per,
                &mut guess,
            )
            .expect("surface 2 guess");
        assert_eq!(v.surface2_rail, Some(1));
        assert_eq!(v.surface2_index, 2);
        assert_eq!(guess.len(), 5);
        assert!((guess[2] - 0.1).abs() < 1e-9 && (guess[3] - 0.2).abs() < 1e-9);
        assert_eq!(per, vec![false, false, false]);
        // the temporary out-of-bounds change is undone
        let base2 = fs.solver.rail(1).expect("s1").base_surface();
        assert_eq!(out_of_bounds_enabled(base2), Some(false));
        assert!(
            fs.is_kind_of(CONSTANT_DISTANCE_FS_TYPE)
                && fs.is_kind_of(crate::geom::object::OBJECT_TYPE)
        );
        assert!(fs.can_make_analytic());
        assert_eq!(fs.jacobian_size(), 5);
    }

    #[test]
    fn a_shallow_station_can_solve_above_the_chord_radius_limit() {
        use crate::blend::fillet_solver::p3::StepSolveOutcome;
        use crate::intersect::surface_intersector::p1::SrfIndex;
        use crate::surface::plane::Plane;
        use crate::surface::procedural_blend::chamfer::{ChamferDefinition, ChamferSize};

        let k = Kernel::default();
        let setback = 0.2;
        let angle = 2.0_f64.to_radians();
        // At mid-arc one normal has rotated 45 degrees from the station normal.
        let reference = PI - det::acos(det::cos(angle) * std::f64::consts::FRAC_1_SQRT_2);
        let chamfer = ChamferDefinition::new(ChamferSize::Distances([setback; 2]), reference)
            .unwrap()
            .at_every_station()
            .unwrap();
        let distance = chamfer.offsets().unwrap()[0] * std::f64::consts::SQRT_2;
        let expected = setback / det::tan(0.5 * angle);
        assert!(expected > 10.0 * distance);

        let domain = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        let mut solver = FilletSolver::new(1e-7, 0.35, 0.175);
        solver.chamfer = Some(chamfer);
        solver.orientations = [1.0; 2];
        for (i, x) in [Vec3::X, Vec3::new(det::cos(angle), 0.0, -det::sin(angle))]
            .into_iter()
            .enumerate()
        {
            let plane = Plane::new(Vec3::ZERO, x, Vec3::Y, Vec2::new(1.0, 1.0), &domain);
            solver.surfaces[i] = Some(OffsetSurfaceSlot {
                key: i as u64,
                surface: OffsetSurface::new(
                    &k,
                    0.0,
                    Surface::from(plane),
                    SurfaceId::Free(i as u32),
                    SS_UNKNOWN,
                )
                .unwrap(),
            });
        }

        let mut fs = ConstantDistanceFs { solver, distance };
        // The two rails are parallel to Y. Their centre is d along X and r above
        // the first face. Step past v = 1 to make the trace intersect that UV edge.
        let uv = Point2::new(0.0, 0.0);
        let mut point = TsectPnt::new();
        assert!(FilletSolver::point_on_plane_solve(
            &mut fs,
            &k,
            None,
            Vec3::ZERO,
            Vec3::Y,
            &domain,
            &domain,
            uv,
            uv,
            &mut point
        )
        .unwrap());
        assert!((point.user_doubles[0] - expected).abs() < 1e-9);

        for rail in [SrfIndex::First, SrfIndex::Second] {
            *point.uv_deriv_mut(rail) = Vec2::new(0.0, 1.0);
        }
        *point.crv_deriv_mut() = Vec3::Y;
        *point.crv_pos_mut() = Vec3::new(setback, 0.0, expected);
        let mut next = TsectPnt::new();
        let mut step = 1.5;
        let mut outcome = StepSolveOutcome::default();
        FilletSolver::step_solve(
            &mut fs,
            &k,
            None,
            &point,
            &mut step,
            &domain,
            &domain,
            &mut next,
            &mut outcome,
        )
        .unwrap();
        assert!(outcome.clipped && outcome.found_good_point);
        assert!((step - 1.0).abs() < 1e-9);
        assert!((next.uv_pos(SrfIndex::First).y - 1.0).abs() < 1e-9);
        assert!((next.user_doubles[0] - expected).abs() < 1e-9);

        let mut clipped = crate::blend::fillet_solver::p1::FindClippedRadiusEfo::new(
            &mut fs.solver,
            0,
            &[domain; 2],
            SurfParamType::U,
            0.0,
            [uv; 2],
            distance,
        )
        .unwrap();
        for radius in [f64::INFINITY, f64::NAN, -1.0] {
            assert!(matches!(
                clipped.evaluate(&k, radius),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        let parallel = equal_setback_radius(setback, [Vec3::Z; 2]).unwrap_err();
        assert!(matches!(
            parallel.blend_failure(),
            Some(crate::error::blend::BlendFailure::Trace(
                TraceFailure::EdgeFacesTangent { .. }
            ))
        ));
    }

    #[test]
    fn base_curve_snaps_extends_and_keeps_the_extension() {
        let k = &Kernel::default();
        let mut fs = CurveBasedFs::new(1e-6, 0.5, 0.03);
        assert!(matches!(
            fs.evaluate_base_curve(k, 0.5, 1),
            Err(SolidError::InvalidInput { .. })
        ));
        fs.set_original_curve(Some(Curve::from(line(p(0.0, 0.0, 0.0), p(2.0, 0.0, 0.0)))));
        let v = fs.evaluate_base_curve(k, 1.0 + 1e-12, 0).expect("snap");
        assert_eq!(v.first().copied(), Some(p(2.0, 0.0, 0.0)));
        assert!(fs.extended.is_none());
        let v = fs.evaluate_base_curve(k, 1.5, 1).expect("extend");
        assert!((v[0].x - 3.0).abs() < 1e-12);
        let ext = fs.extended.as_ref().expect("extended").natural_interval();
        assert!(ext.max() >= 2.0 - 1e-12);
        // a non B-spline curve cannot be extended
        let mut h = CurveBasedFs::new(1e-6, 0.5, 0.03);
        h.set_original_curve(Some(Curve::from(
            crate::curve::hermite_curve::HermiteCurve::new(
                p(0.0, 0.0, 0.0),
                p(1.0, 0.0, 0.0),
                p(1.0, 1.0, 0.0),
                p(0.0, 1.0, 0.0),
                3,
            ),
        )));
        assert_eq!(
            h.evaluate_base_curve(k, 2.0, 0).unwrap_err(),
            SolidError::blend_trace(OP_BASE, TraceFailure::CurveNotExtendable)
        );
        assert_eq!(fs.type_string(), "SmCurveBasedFS_TYPE");
    }

    /// tangency-labs/solidcraft#20705: past an arc's end the edge curve runs on as its end
    /// span's polynomial, so it stays on the arc's circle and its parameter keeps the speed it
    /// has at the end. A variable round reads its radius law by that parameter: with upstream's
    /// G1 extension (tangent kept, speed not) the radius by distance turned at the edge's end,
    /// and the skin's hold split the spans about the turn to its station cap.
    #[test]
    fn base_curve_runs_on_past_an_arc_on_its_circle_at_its_end_speed() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_curve::NurbCircleParam;
        let k = &Kernel::default();
        let radius = 960.0;
        let frame = Axis2Placement::new(p(0.0, 0.0, 720.0), Vec3::X, Vec3::Y);
        let arc = BSplineCurve::create_circle_segment(
            3,
            &frame,
            radius,
            -90.0,
            0.0,
            NurbCircleParam::Quadratic,
        )
        .expect("arc");
        let ivl = arc.natural_interval();
        let at_end = arc.evaluate(ivl.max(), 1, true, true).expect("end");
        let at_start = arc.evaluate(ivl.min(), 1, true, true).expect("start");
        let mut fs = CurveBasedFs::new(1e-6, 0.5, 0.03);
        fs.set_original_curve(Some(Curve::from(arc)));
        let len = ivl.length();
        for (t, end) in [(ivl.max(), &at_end), (ivl.min(), &at_start)] {
            let out = if t == ivl.max() { 1.0 } else { -1.0 };
            // well past the end: on the circle (z = 720, at the radius from its axis)
            let far = fs
                .evaluate_base_curve(k, t + out * 0.05 * len, 0)
                .expect("extend");
            let q = far[0];
            assert!(
                (q.z - 720.0).abs() < 1e-9 * radius,
                "{q:?} leaves the arc's plane"
            );
            let off = (det::hypot(q.x, q.y) - radius).abs();
            assert!(off < 1e-9 * radius, "{q:?} is {off} off the arc's circle");
            // just past the end: the end's first derivative, its speed included
            let near = fs
                .evaluate_base_curve(k, t + out * 1e-7 * len, 1)
                .expect("near");
            let (d, d_end) = (near[1], end[1]);
            let jump = (d - d_end).length() / d_end.length();
            assert!(
                jump < 1e-5,
                "the parameter's derivative jumps by {jump} past the end: {d:?} after {d_end:?}"
            );
            fs.extended = None;
        }
    }

    #[test]
    fn surface_surface_extension_of_a_plane() {
        let k = Kernel::default();
        let fs = SurfaceSurfaceFs {
            base: cr(),
            uv_guesses: [Point2::new(0.5, 0.5); 2],
            trim_type: BoundaryTrimmingType::Minimal,
        };
        let mut d = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 2.0));
        fs.setup_offset_extension(&k, &plane_surface(0.0), &mut d)
            .expect("extension");
        assert_eq!(
            (d.min().x, d.min().y, d.max().x, d.max().y),
            (-0.5, -1.0, 1.5, 3.0)
        );
        let mut fs = fs;
        fs.set_fillet_trim_type(BoundaryTrimmingType::Bevel);
        assert_eq!(fs.trim_type, BoundaryTrimmingType::Bevel);
    }

    #[test]
    fn failed_radius_law_keeps_both_offset_distances() {
        let mut curve_based = CurveBasedFs::new(1e-6, 0.5, 0.03);
        curve_based.solver = cr().solver;
        let mut fs = VariableRadiusFs {
            curve_based,
            law: FilletLaw::new(FilletLawKind::Base),
            law_orientation: false,
            law_interval: Extent1d::from_min_max(0.0, 1.0),
        };
        let distances = |fs: &VariableRadiusFs| {
            fs.curve_based
                .solver
                .surfaces
                .each_ref()
                .map(|s| s.as_ref().unwrap().surface.offset_distance())
        };
        let before = distances(&fs);
        let mut point = TsectPnt::new();
        point.user_doubles[0] = 0.5;
        let expected = fs.law.evaluate(0.5, &fs.law_interval, false).unwrap_err();
        assert_eq!(fs.setup_offset_values(&point).unwrap_err(), expected);
        assert_eq!(distances(&fs), before);
    }

    #[test]
    fn variable_radius_queries() {
        let k = &Kernel::default();
        let mut cb = CurveBasedFs::new(1e-6, 0.5, 0.03);
        cb.solver
            .set_fillet_surface_generator(Some(FilletSurfaceGenerator::Circular(
                CircularCrossSectionFsg::default(),
            )));
        let mut fs = VariableRadiusFs {
            curve_based: cb,
            law: FilletLaw::new(FilletLawKind::Linear {
                start_radius: 1.0,
                end_radius: 1.0 + 1e-13,
            }),
            law_orientation: false,
            law_interval: Extent1d::from_min_max(0.0, 1.0),
        };
        assert!(!fs.offset_radii_can_change().expect("can change"));
        fs.law.kind = FilletLawKind::Linear {
            start_radius: 1.0,
            end_radius: 2.0,
        };
        assert!(fs.offset_radii_can_change().expect("can change"));
        fs.curve_based.solver.set_fillet_surface_generator(None);
        assert!(fs.offset_radii_can_change().is_err());
        // the base SetExtensionFlags dereferences the missing edge uses
        assert!(matches!(
            fs.set_extension_flags(
                k,
                &Brep::new(),
                &crate::blend::fillet_solver::p1::NoExtensionCorners
            ),
            Err(SolidError::InvalidInput { .. })
        ));
        // the law evaluates (1.25); the solver has no offset surfaces to set
        let mut t = TsectPnt::new();
        t.user_doubles[0] = 0.25;
        assert!(matches!(
            fs.setup_offset_values(&t),
            Err(SolidError::InvalidInput { .. })
        ));
        fs.set_fillet_law_interval(Extent1d::from_min_max(2.0, 3.0));
        assert_eq!(fs.fillet_law_interval().max(), 3.0);
        assert_eq!(fs.jacobian_size(), 5);
    }

    #[test]
    fn linear_and_circular_sections_of_a_box_edge() {
        let k = Kernel::default();
        let r1 = line(p(0.0, 0.0, 1.0), p(5.0, 0.0, 1.0));
        let r2 = line(p(0.0, 1.0, 0.0), p(5.0, 1.0, 0.0));
        let ruled = LinearCrossSectionFsg
            .create_surface(&r1, &r2)
            .expect("ruled");
        assert!(ruled.gw_nurb().is_some());

        let mut c = Curve::from(line(p(0.0, 1.0, 1.0), p(5.0, 1.0, 1.0)));
        let (mut a, mut b) = (r1.copy(), r2.copy());
        let s = CircularCrossSectionFsg::default()
            .create_surface_from_curves(&k, &mut c, &mut a, &mut b, 1e-6, false)
            .expect("circular");
        // knots were added to reach four cross sections
        assert_eq!(a.knots(None).expect("knots").0.len(), 4);
        let corner = s.evaluate_point(Point2::new(0.0, 0.0)).expect("point");
        assert!(corner.distance(p(0.0, 0.0, 1.0)) < 1e-6);

        // a zero radius section
        let mut c = Curve::from(line(p(0.0, 0.0, 1.0), p(5.0, 0.0, 1.0)));
        let (mut a, mut b) = (r1.copy(), r2.copy());
        assert_eq!(
            CircularCrossSectionFsg::default()
                .create_surface_from_curves(&k, &mut c, &mut a, &mut b, 1e-6, false)
                .unwrap_err(),
            SolidError::blend_solver(OP_CIRC, SolverFailure::RadiusVanishes { radius: 0.0 })
        );
    }

    #[test]
    fn guess_sphere_solve_starts_from_the_sphere() {
        let mut fs = cr();
        let g = GuessSphereSolve::new(p(1.0, 2.0, 3.0), 0.5, &mut fs);
        assert_eq!(g.base.plane_abc, p(1.0, 2.0, 3.0));
        assert_eq!(g.base.plane_d, 0.5);
        assert!(!g.base.plane_adjusts);
    }

    #[test]
    fn circular_centre_line_dispatches_on_its_line_kind() {
        let k = Kernel::default();
        let r1 = line(p(0.0, 0.0, 1.0), p(5.0, 0.0, 1.0));
        let r2 = line(p(0.0, 1.0, 0.0), p(5.0, 1.0, 0.0));
        // an SmLine centre line whose NURB was elevated to degree 3 (as
        // MakeCurvesCompatible does in SmOffsetGeometryCreation::EdgeuseOffset):
        // SmLine::GetDegree still answers 1, so the ruled (sweep) branch runs
        let mut lc = Curve::from(crate::curve::line::Line::from_points(
            p(0.0, 1.0, 1.0),
            p(5.0, 1.0, 1.0),
            3,
        ));
        nurb_part_mut(&mut lc)
            .expect("nurb")
            .expect("line kind")
            .degree_elevate(3)
            .expect("elevate");
        assert_eq!(lc.degree().expect("degree"), 1);
        let (mut a, mut b) = (r1.copy(), r2.copy());
        let swept = CircularCrossSectionFsg::default()
            .create_surface_from_curves(&k, &mut lc, &mut a, &mut b, 1e-6, false)
            .expect("swept");
        // the same NURB as a plain B-spline (degree 3) takes the skinned branch
        let mut bc = Curve::from(nurb_part_mut(&mut lc).expect("nurb").expect("kind").clone());
        assert_eq!(bc.degree().expect("degree"), 3);
        let (mut a, mut b) = (r1.copy(), r2.copy());
        let skinned = CircularCrossSectionFsg::default()
            .create_surface_from_curves(&k, &mut bc, &mut a, &mut b, 1e-6, false)
            .expect("skinned");
        let rows = |s: &BSplineSurface| {
            (
                s.number_control_points(SurfParamType::U),
                s.number_control_points(SurfParamType::V),
            )
        };
        // the ruled surface spans the two end sections; the skin all four
        assert_eq!(rows(&swept), (2, 7));
        assert_eq!(rows(&skinned), (4, 7));

        // a centre line that is no SmBSplineCurve kind cannot bind rCenterLine
        let mut hc = Curve::from(crate::curve::hermite_curve::HermiteCurve::default());
        let (mut a, mut b) = (r1.copy(), r2.copy());
        assert!(matches!(
            CircularCrossSectionFsg::default()
                .create_surface_from_curves(&k, &mut hc, &mut a, &mut b, 1e-6, false),
            Err(SolidError::InvalidInput { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
