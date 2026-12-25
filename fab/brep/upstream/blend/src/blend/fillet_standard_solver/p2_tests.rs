
    use super::*;

    /// A G^n section certificate that spent its work budget is not flattened to `SM_ERR`.
    #[test]
    fn a_certificate_past_its_budget_is_not_flattened_to_sm_err() {
        let e = SolidError::blend(
            "t",
            BlendFailure::NotCertified {
                halvings: 1,
                stations: 2,
            },
        );
        assert_eq!(as_sm_err(e.clone(), "op"), e);
    }

    /// Another failure of loading the equations becomes `SM_ERR` as
    /// [`SolverFailure::JacobianNotLoaded`], carrying the failure as its cause, which
    /// decides the defect-or-refusal reading.
    #[test]
    fn a_failed_jacobian_load_keeps_its_cause() {
        let inner = SolidError::blend_null_defect("blend::inner", "why");
        let e = as_sm_err(inner.clone(), "op");
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::Solver(SolverFailure::JacobianNotLoaded))
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.cause(), Some(&inner));
        assert!(e.is_defect());
    }

    /// The causes this file's sites name keep their sites' statuses, take their classes
    /// from the cause, and read as no phrase.
    #[test]
    fn p2_causes_keep_their_status_and_class() {
        use crate::error::{ErrorKind, SM_ERR, SM_ERR_NULL_POINTER};
        let fillet_geom = FilletGeomId(0);
        let cases = [
            (
                BlendFailure::FilletSetUpInvalid(FilletSetUp::ReferenceCurve),
                ErrorKind::InvalidInput,
                SM_ERR_NULL_POINTER,
            ),
            (
                BlendFailure::FilletSetUpInvalid(FilletSetUp::SolverOriginalCurve),
                ErrorKind::InvalidInput,
                SM_ERR_NULL_POINTER,
            ),
            (
                BlendFailure::FilletSetUpInvalid(FilletSetUp::SolverExecutive),
                ErrorKind::InvalidInput,
                SM_ERR_NULL_POINTER,
            ),
            (
                BlendFailure::Solver(SolverFailure::FilletGeomWithoutRail {
                    fillet_geom,
                    side: 1,
                }),
                ErrorKind::InvalidInput,
                SM_ERR_NULL_POINTER,
            ),
            (
                BlendFailure::Solver(SolverFailure::RailEdgeUseCount {
                    fillet_geom,
                    side: 0,
                    count: 1,
                }),
                ErrorKind::InvalidInput,
                SM_ERR,
            ),
            (
                BlendFailure::Solver(SolverFailure::IntersectionPointBeforeCurve {
                    parameter: -0.5,
                }),
                ErrorKind::OutsideDomain,
                SM_ERR,
            ),
            (
                BlendFailure::Solver(SolverFailure::NoSingleCurveFoot { count: 0 }),
                ErrorKind::NotFound,
                SM_ERR,
            ),
            (
                BlendFailure::Solver(SolverFailure::OffsetNormalVanishes {
                    side: 1,
                    u: 0.5,
                    v: 0.25,
                }),
                ErrorKind::Degenerate,
                SM_ERR,
            ),
            (
                BlendFailure::Solver(SolverFailure::OffsetNormalsParallel),
                ErrorKind::Degenerate,
                SM_ERR,
            ),
            (
                BlendFailure::Trace(TraceFailure::BaseDerivativeZero),
                ErrorKind::Degenerate,
                SM_ERR,
            ),
            (
                BlendFailure::Trace(TraceFailure::NoSingleSurfaceFoot { count: 2 }),
                ErrorKind::NotFound,
                SM_ERR,
            ),
            (
                BlendFailure::Trace(TraceFailure::JointWeightNotPositive {
                    joined: 1.0,
                    piece: 0.0,
                }),
                ErrorKind::Unsupported,
                SM_ERR,
            ),
        ];
        for (cause, class, status) in cases {
            let e = Failure::new("blend::op", cause).into_error();
            assert_eq!(e.kind(), class, "{cause:?}");
            assert_eq!(e.upstream_status(), Some(status), "{cause:?}");
            assert!(!cause.is_phrase(), "{cause:?}");
            assert!(!e.is_defect(), "{cause:?}");
        }
        for why in [
            FIRST_PARTIALS,
            PIECE_IS_PROCEDURAL_BLEND,
            PIECES_JOINED,
            KNOT_MULTIPLICITIES,
        ] {
            let e = defect("blend::op", why);
            assert!(e.is_defect());
            assert_eq!(e.upstream_status(), Some(SM_ERR));
        }
    }

    /// A rational biquadratic Bezier patch with weight `w` on every control point.
    fn rational_patch(w: f64) -> BSplineSurface {
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let net = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| CPoint::weighted(Vec3::new(f64::from(i), f64::from(j), 0.0), w))
                    .collect()
            })
            .collect();
        let k = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        BSplineSurface::from_gw_nurb(&NurbSurface::new(net, 2, 2, k.clone(), k).unwrap())
    }

    #[test]
    fn a_joint_weight_that_is_not_positive_is_named() {
        let mut piece = rational_patch(2.0);
        // equal weights: the piece is already on the joined surface's scale
        scale_to_joint(&rational_patch(2.0), &mut piece).unwrap();
        let mut joined = rational_patch(2.0);
        let nurb = joined.get_or_create_gw_nurb().unwrap();
        let n = nurb.n();
        nurb.cpt_mut(n, 0).unwrap().w = 0.0;
        let e = scale_to_joint(&joined, &mut piece).unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::Trace(TraceFailure::JointWeightNotPositive {
                joined: 0.0,
                piece: 2.0,
            }))
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.kind(), crate::error::ErrorKind::Unsupported);
    }

    #[test]
    fn a_reversed_rational_law_reverses_its_points_and_weights() {
        use crate::blend::fillet_standard_solver::p1::{FilletLaw, FilletLawKind};
        use crate::nurbs::b_spline_curve::{BSplineCurveForm, CanonicalData, KnotType};
        let cps = [p(1.0, 0.0, 0.0), p(2.0, 0.0, 0.0), p(4.0, 0.0, 0.0)];
        let law_curve = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 2,
            control_points: &cps,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[3, 3],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0, 3.0, 5.0]),
            trim: None,
        })
        .unwrap();
        let law = FilletLaw::new(FilletLawKind::BSpline {
            law_curve,
            extended_law: None,
        });
        let ball = |reverse| LawBall {
            has_edgeuse: true,
            edge: None,
            law: law.clone(),
            interval: Extent1d::from_raw(0.0, 1.0),
            reverse,
            span: None,
        };
        let forward = law_in_parameter(&ball(false)).unwrap().unwrap();
        let forward = forward.canonical().unwrap();
        assert_eq!(forward.control_points, cps.to_vec());
        assert_eq!(forward.weights, vec![1.0, 3.0, 5.0]);
        let reversed = law_in_parameter(&ball(true)).unwrap().unwrap();
        let reversed = reversed.canonical().unwrap();
        assert_eq!(reversed.control_points, vec![cps[2], cps[1], cps[0]]);
        assert_eq!(reversed.weights, vec![5.0, 3.0, 1.0]);
    }
    use crate::blend::fillet_standard_solver::p1::{
        FilletLawKind, CONSTANT_RADIUS_FS_TYPE, SURFACE_SURFACE_FS_TYPE, VARIABLE_RADIUS_FS_TYPE,
    };
    use crate::curve::line::Line;
    use crate::geom::vector2d::Vec2;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::plane::Plane;

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    /// The plane through the origin spanned by `x` (1, 0, 0) and `y` over `[0, 1]^2`.
    fn plane(y: Vec3) -> Surface {
        Surface::from(Plane::new(
            p(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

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

    /// #36730: a bar's top drawn as one spline, flat up to y = 0.7925 and bent up from there. Under
    /// a line on the flat it is the plane z = 8; under one on the bend, or across the joint, it is
    /// none. Its control points moved by more than their rounding are no plane either.
    #[test]
    fn a_spline_face_is_a_plane_only_under_a_line_on_its_flat_part() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as Nurb;
        use crate::surface::surface::SurfaceKind;
        let top = |lift: f64| {
            let rows = [
                (-8.0, 8.0),
                (-3.686, 8.0 + lift),
                (0.7925, 8.0),
                (5.271, 8.0),
                (8.0, 11.0),
            ];
            let net = rows
                .iter()
                .map(|&(y, z)| [-20.0, 20.0].map(|x| CPoint::new(x, y, z, NOW)).to_vec())
                .collect();
            let u = vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0];
            let net = Nurb::new(net, 2, 1, u, vec![0.0, 0.0, 40.0, 40.0]).unwrap();
            Surface::from(BSplineSurface::from_nurb(net, false))
        };
        let line = |u0: f64, u1: f64| {
            let (a, b) = (Point3::new(u0, 0.0, 0.0), Point3::new(u1, 18.0, 0.0));
            BSplineCurve::create_line_segment(2, a, b).unwrap()
        };
        let flat = flat_under(&top(0.0), &line(0.05, 0.05)).unwrap().unwrap();
        let SurfaceKind::Plane(plane) = flat.kind() else {
            panic!("a plane");
        };
        assert_eq!(plane.position().origin().z, 8.0);
        assert!(plane.position().z_axis().cross(Vec3::Z).length() < 1e-15);
        assert!(flat_under(&top(0.0), &line(0.05, 1.0)).unwrap().is_some());
        for (u0, u1) in [(1.5, 1.5), (0.05, 1.5)] {
            assert!(flat_under(&top(0.0), &line(u0, u1)).unwrap().is_none());
        }
        assert!(flat_under(&top(1e-9), &line(0.05, 0.05)).unwrap().is_none());
    }

    #[test]
    fn a_mixed_support_round_keeps_the_ordinary_skin_when_refinement_cannot_certify_it() {
        use crate::blend::fillet_solver::p1::FilletSurfaceGenerator;
        use crate::nurbs::b_spline_surface::SurfParamType;
        use crate::surface::offset_surface::OffsetSurface as SurfaceOffset;
        use crate::surface::surface::SurfaceKind;

        let k = Kernel::default();
        let radius = 1.0;
        let tolerance = 1e-8;
        let ball = CircleBall {
            radii: Some([radius; 2]),
            chord: None,
            chamfer: None,
            keeps_own_offset: false,
            ang_tol_rad: 1e-3,
            law: None,
        };
        let support = Surface::from(Plane::new(
            Vec3::X,
            Vec3::Y,
            Vec3::Z,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        let support = Surface::from(SurfaceOffset::new(&k, -radius, support, true, 0).unwrap());
        // The rail's xy projection is a unit quarter circle. Adding (-y, x)
        // to that rail gives the second boundary of a ruled tangent support.
        // The centre and both rails use the same rational z parameter.
        let curve = |xy: [(f64, f64); 3]| {
            let points = xy
                .into_iter()
                .zip([0.0, 0.5, 1.0])
                .zip([1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0])
                .map(|(((x, y), z), w)| CPoint::weighted(p(x, y, z), w))
                .collect();
            BSplineCurve::from_nurb(
                NurbCurve::new(points, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap(),
                3,
                false,
            )
        };
        for approximate_arcs in [true, false] {
            let fsg = CircularCrossSectionFsg {
                approximate_arcs,
                ..Default::default()
            };
            let xy = if approximate_arcs {
                [(0.0, 1.0); 3]
            } else {
                [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
            };
            let mut centre = curve([(0.0, 0.0); 3]);
            let mut left = curve([(1.0, 0.0); 3]);
            let mut right = curve(xy);
            let outer = curve(xy.map(|(x, y)| (x - y, y + x)));
            let spline =
                BSplineSurface::create_ruled_surface(&right, &outer, SurfParamType::V).unwrap();
            let spline =
                Surface::from(SurfaceOffset::new(&k, radius, spline.into(), true, 0).unwrap());
            let mut uv_left = line(Vec3::ZERO, Vec3::Y);
            let mut uv_right = line(Vec3::ZERO, Vec3::X);
            let mut ordinary_centre = centre.copy();
            let mut ordinary_left = left.copy();
            let mut ordinary_right = right.copy();
            let ordinary = fsg
                .create_surface(
                    &k,
                    tolerance,
                    FilletSolverType::ConstRadius,
                    &mut ordinary_centre,
                    &mut ordinary_left,
                    &mut ordinary_right,
                )
                .unwrap();
            let (surface, pieces) = FilletSurfaceGenerator::Circular(fsg)
                .create_surface_replacing_uv(
                    &k,
                    tolerance,
                    FilletSolverType::ConstRadius,
                    Some(&mut centre),
                    &mut left,
                    &mut right,
                    &[],
                    [&support, &spline],
                    [&mut uv_left, &mut uv_right],
                    Some(&ball),
                )
                .unwrap();
            assert!(pieces.is_none());
            let SurfaceKind::BSpline(skin) = surface.kind() else {
                panic!("expected the ordinary circular skin");
            };
            assert_eq!(skin.gw_nurb().unwrap(), ordinary.gw_nurb().unwrap());
            assert_eq!(
                centre.gw_nurb().unwrap(),
                ordinary_centre.gw_nurb().unwrap()
            );
            assert_eq!(left.gw_nurb().unwrap(), ordinary_left.gw_nurb().unwrap());
            assert_eq!(right.gw_nurb().unwrap(), ordinary_right.gw_nurb().unwrap());
        }
    }

    #[test]
    fn a_collapsed_round_keeps_the_original_fit_when_no_radius_bound_passes() {
        let k = Kernel::default();
        let fsg = CircularCrossSectionFsg {
            approximate_arcs: false,
            ..Default::default()
        };
        let tolerance = 4e-5;
        let radius = 2.0;
        let mut centre = line(p(0.0, 0.0, 0.0), p(0.0, 0.0, 1.0));
        let mut left = line(p(1.0, 0.0, 0.0), p(1.0, 0.0, 1.0));
        let mut right = line(p(1.0, 0.0, 0.0), p(0.0, 1.0, 1.0));
        let mut original_centre = centre.copy();
        let original = fsg
            .create_surface(
                &k,
                tolerance,
                FilletSolverType::ConstRadius,
                &mut original_centre,
                &mut left.copy(),
                &mut right.copy(),
            )
            .unwrap();
        assert!(!crate::blend::fillet_intersector::round_within_radius(
            &k,
            &original,
            &original_centre,
            radius,
            tolerance
        )
        .unwrap());

        let result = fsg
            .create_radius_checked_skin(&k, tolerance, radius, &mut centre, [&mut left, &mut right])
            .unwrap();
        assert_eq!(result.gw_nurb().unwrap(), original.gw_nurb().unwrap());
    }

    /// A rolling-ball corner: z = 0 (normal +z, offset up) and y = 0 (normal -y,
    /// offset towards +y) with radius `r`; the offsets meet on `y = z = r`.
    fn corner(k: &Kernel, r: f64) -> ConstantRadiusAssistedFs {
        let mut s0 = OffsetSurface::new(
            k,
            r,
            plane(Vec3::new(0.0, 1.0, 0.0)),
            SurfaceId::Free(0),
            SS_UNKNOWN,
        )
        .expect("offset");
        let mut s1 = OffsetSurface::new(
            k,
            -r,
            plane(Vec3::new(0.0, 0.0, 1.0)),
            SurfaceId::Free(1),
            SS_UNKNOWN,
        )
        .expect("offset");
        s0.set_allow_extension(true);
        s1.set_allow_extension(true);
        ConstantRadiusAssistedFs::from_parts(
            1e-6,
            30.0 * PI / 180.0,
            2.0 * PI / 180.0,
            [r, r],
            [Some(s0), Some(s1)],
            [1.0, -1.0],
            [None, None],
        )
    }

    #[test]
    fn guess_plane_solve_finds_the_ball_on_a_corner() {
        let k = Kernel::default();
        let mut fs = corner(&k, 0.25);
        let d = Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0);
        let mut t = TsectPnt::new();
        let found = fs
            .guess_point_on_plane_solve(
                &k,
                p(0.4, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                &d,
                &d,
                Point2::new(0.45, 0.3),
                Point2::new(0.35, 0.2),
                &mut t,
            )
            .expect("solve");
        assert!(found);
        let (a, b) = (t.uv_pos(SrfIndex::First), t.uv_pos(SrfIndex::Second));
        assert!(
            (a.x - 0.4).abs() < 1e-6 && (a.y - 0.25).abs() < 1e-6,
            "{a:?}"
        );
        assert!(
            (b.x - 0.4).abs() < 1e-6 && (b.y - 0.25).abs() < 1e-6,
            "{b:?}"
        );
        // LoadJacobian set the offsets to radius times orientation (as they were)
        assert_eq!(fs.surface(1).expect("s1").offset_distance(), -0.25);
    }

    #[test]
    fn point_on_plane_solve_finds_the_ball_on_a_corner() {
        use crate::blend::fillet_intersector::FilletSolverOps as IntersectorOps;
        let k = Kernel::default();
        let mut fs = corner(&k, 0.25);
        let d = Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0);
        let mut t = TsectPnt::new();
        let found = point_on_plane_solve(
            &mut fs,
            &k,
            None,
            p(0.4, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            &d,
            &d,
            Point2::new(0.45, 0.3),
            Point2::new(0.35, 0.2),
            &mut t,
        )
        .expect("solve");
        assert!(found);
        // the first offset surface's point lies on the plane x = 0.4, on the ball's
        // centre line y = z = 0.25
        let c = t.srf_pos(SrfIndex::First);
        assert!(
            (c.x - 0.4).abs() < 1e-6 && (c.y - 0.25).abs() < 1e-6 && (c.z - 0.25).abs() < 1e-6,
            "{c:?}"
        );
        // the intersector's virtual dispatches to the same override
        let mut fs2 = corner(&k, 0.25);
        let mut t2 = TsectPnt::new();
        let found2 = IntersectorOps::point_on_plane_solve(
            &mut fs2,
            &k,
            p(0.4, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            &d,
            &d,
            Point2::new(0.45, 0.3),
            Point2::new(0.35, 0.2),
            &mut t2,
        )
        .expect("solve");
        assert!(found2);
        assert_eq!(t2.srf_pos(SrfIndex::First), c);
        // and so does the solver's own virtual (StepSolve, sm_FindFilletTsectPnt), not
        // the base SmFilletSolver::PointOnPlaneSolve
        let mut fs3 = corner(&k, 0.25);
        let mut t3 = TsectPnt::new();
        let ops: &mut dyn FilletSolverOps = &mut fs3;
        let found3 = ops
            .point_on_plane_solve(
                &k,
                None,
                p(0.4, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                &d,
                &d,
                Point2::new(0.45, 0.3),
                Point2::new(0.35, 0.2),
                &mut t3,
            )
            .expect("solve");
        assert!(found3);
        assert_eq!(t3.srf_pos(SrfIndex::First), c);
    }

    #[test]
    fn surface_surface_initial_values_use_its_extension() {
        let k = Kernel::default();
        let mut fs = SurfaceSurfaceFs::new(
            &k,
            &mut FilletBrep::new(),
            FilletSolverId(0),
            1e-6,
            0.5,
            0.03,
            [0.25, 0.25],
            [
                (plane(Vec3::new(0.0, 1.0, 0.0)), SurfaceId::Free(0)),
                (plane(Vec3::new(0.0, 0.0, 1.0)), SurfaceId::Free(1)),
            ],
            [true, false],
            [Point2::new(0.5, 0.25), Point2::new(0.5, 0.25)],
        )
        .expect("solver");
        assert_eq!(fs.trim_type, BoundaryTrimmingType::Minimal);
        assert!(fs.is_kind_of(SURFACE_SURFACE_FS_TYPE) && fs.is_kind_of(CONSTANT_RADIUS_FS_TYPE));
        let mut s1 = fs.base.surface(0).expect("s0").clone();
        let mut ivls = ExtentNd::new(4);
        let mut per = vec![false, false];
        let mut guess = vec![0.5, 0.25];
        let v = fs
            .load_initial_values(
                &k, None, true, 0, &mut s1, 0, &mut ivls, &mut per, &mut guess,
            )
            .expect("initial values")
            .expect("computed");
        assert_eq!((v.surface2_rail, v.surface2_index), (1, 2));
        assert_eq!(guess.len(), 4);
        assert!((guess[2] - 0.5).abs() < 1e-9 && (guess[3] - 0.25).abs() < 1e-9);
        // the domain extended by half its size on both sides
        let iv = ivls.get(2).expect("u interval");
        assert_eq!((iv.min(), iv.max()), (-0.5, 1.5));
        assert_eq!(per.len(), 4);

        // a plain constant-radius solver runs the base SetupOffsetExtension (wired)
        let mut cr = fs.base.clone();
        let (mut ivls2, mut per2, mut guess2) =
            (ExtentNd::new(4), vec![false, false], vec![0.5, 0.25]);
        let r = cr
            .load_initial_values(
                &k,
                None,
                true,
                0,
                &mut s1,
                0,
                &mut ivls2,
                &mut per2,
                &mut guess2,
            )
            .expect("base initial values");
        assert!(r.is_some());
        // nothing to do without the second surface
        assert!(cr
            .load_initial_values(&k, None, false, 0, &mut s1, 0, &mut ivls, &mut per, &mut guess)
            .expect("no-op")
            .is_none());
    }

    #[test]
    fn calc_fillet_geom_rejects_parallel_planes_then_steps() {
        let k = Kernel::default();
        let parallel = |z: f64| {
            Surface::from(Plane::new(
                p(0.0, 0.0, z),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec2::new(1.0, 1.0),
                &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            ))
        };
        let g = [Point2::new(0.5, 0.5), Point2::new(0.5, 0.5)];
        let mut fs = SurfaceSurfaceFs::new(
            &k,
            &mut FilletBrep::new(),
            FilletSolverId(0),
            1e-6,
            0.5,
            0.03,
            [0.1, 0.1],
            [
                (parallel(0.0), SurfaceId::Free(0)),
                (parallel(1.0), SurfaceId::Free(1)),
            ],
            [true, false],
            g,
        )
        .expect("solver");
        let e = fs.calc_fillet_geom(&k).unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::Solver(SolverFailure::OffsetNormalsParallel))
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        let mut fs = SurfaceSurfaceFs::new(
            &k,
            &mut FilletBrep::new(),
            FilletSolverId(0),
            1e-6,
            0.5,
            0.03,
            [0.1, 0.1],
            [
                (plane(Vec3::new(0.0, 1.0, 0.0)), SurfaceId::Free(0)),
                (plane(Vec3::new(0.0, 0.0, 1.0)), SurfaceId::Free(1)),
            ],
            [true, false],
            g,
        )
        .expect("solver");
        let e = fs.calc_fillet_geom(&k).unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::FilletSetUpInvalid(
                FilletSetUp::SolverExecutive
            ))
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
    }

    #[test]
    fn type_queries_and_generators() {
        assert!(constant_radius_assisted_is_kind_of(
            CONSTANT_RADIUS_ASSISTED_FS_TYPE
        ));
        assert!(constant_radius_assisted_is_kind_of(CONSTANT_RADIUS_FS_TYPE));
        assert!(!constant_radius_assisted_is_kind_of(
            VARIABLE_RADIUS_FS_TYPE
        ));

        let k = Kernel::default();
        let law = FilletLaw::new(FilletLawKind::Linear {
            start_radius: 0.1,
            end_radius: 0.2,
        });
        let centre = Curve::from(Line::from_points(p(0.0, 0.0, 0.0), p(1.0, 0.0, 0.0), 3));
        let vr = VariableRadiusFs::from_surfaces(
            &k,
            &mut FilletBrep::new(),
            FilletSolverId(0),
            1e-6,
            0.5,
            0.03,
            [
                (plane(Vec3::new(0.0, 1.0, 0.0)), SurfaceId::Free(0)),
                (plane(Vec3::new(0.0, 0.0, 1.0)), SurfaceId::Free(1)),
            ],
            [1.0, -1.0],
            centre.clone(),
            law.clone(),
            false,
        );
        // the fillet law evaluates
        assert!(vr.is_ok());
        let mut vr = VariableRadiusFs {
            curve_based: CurveBasedFs::new(1e-6, 0.5, 0.03),
            law,
            law_orientation: false,
            law_interval: Extent1d::from_min_max(0.0, 1.0),
        };
        assert!(vr.is_kind_of(VARIABLE_RADIUS_FS_TYPE) && vr.is_kind_of(CURVE_BASED_FS_TYPE));
        assert!(!vr.is_kind_of(CONSTANT_RADIUS_FS_TYPE));
        let mut pseudo = FilletBrep::new();
        let e = vr
            .re_calc_fillet_geom(&k, &mut pseudo, false, None, None)
            .unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::FilletSetUpInvalid(
                FilletSetUp::ReferenceCurve
            ))
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        // (no fillet geometry: upstream reads m_vFilletGeoms[0] out of bounds)
        assert!(matches!(
            vr.re_calc_fillet_geom(&k, &mut pseudo, false, None, Some(&centre)),
            Err(SolidError::InvalidInput { .. })
        ));

        // the generators' CreateSurface: G1 only for the blend curves of a
        // constant-radius solver
        let r1 = line(p(0.0, 0.0, 1.0), p(5.0, 0.0, 1.0));
        let r2 = line(p(0.0, 1.0, 0.0), p(5.0, 1.0, 0.0));
        let mut c = line(p(0.0, 1.0, 1.0), p(5.0, 1.0, 1.0));
        let (mut a, mut b) = (r1.copy(), r2.copy());
        let s = CircularCrossSectionFsg::default()
            .create_surface(
                &k,
                1e-6,
                FilletSolverType::ConstRadius,
                &mut c,
                &mut a,
                &mut b,
            )
            .expect("circular");
        let corner = s.evaluate_point(Point2::new(0.0, 0.0)).expect("point");
        assert!(corner.distance(p(0.0, 0.0, 1.0)) < 1e-6);
    }

    /// A quarter of the unit cylinder about the x axis over `x0..x1`: a cubic in u whose
    /// rows' weights are `rows` (a rational parameterisation of x) by the quarter circle in
    /// v, every weight times `scale` (the same surface for every `scale`).
    fn quarter_cylinder(x0: f64, x1: f64, rows: [f64; 4], scale: f64) -> BSplineSurface {
        use crate::nurbs::b_spline_curve::KnotType;
        use crate::nurbs::b_spline_surface::p1::CanonicalSurfaceData;
        use crate::nurbs::b_spline_surface::BSplineSurfaceForm;
        let h = core::f64::consts::FRAC_1_SQRT_2;
        let arc = [(1.0, 0.0, 1.0), (1.0, 1.0, h), (0.0, 1.0, 1.0)];
        let mut cps = Vec::new();
        let mut wts = Vec::new();
        for (i, f) in rows.into_iter().enumerate() {
            let x = x0 + (x1 - x0) * i as f64 / 3.0;
            for (y, z, w) in arc {
                cps.push(p(x, y, z));
                wts.push(scale * f * w);
            }
        }
        BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 3,
            v_degree: 2,
            control_points: &cps,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[4, 4],
            v_multiplicities: &[3, 3],
            u_knots: &[x0, x1],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&wts),
            uv_domain: None,
        })
        .expect("surface")
    }

    #[test]
    fn a_definition_net_joins_on_the_joined_surface_s_weight_scale() {
        // #14405: each definition's net centres its weights on 1, so neighbouring pieces
        // meet on different homogeneous scales. Joined as they are, the joint row's
        // weights are averaged to neither piece's: the spans either side leave both pieces
        // at the same parameters (here by over 1e-2), the rails' iso curves with them, and
        // the rails (joined by `create_by_joining`, which matches the weights) no longer
        // lie on the surface where the trim looks for them. Put on the joined surface's
        // scale first, the join is the two pieces.
        use crate::nurbs::b_spline_surface::SurfParamType;
        let a = quarter_cylinder(0.0, 1.0, [1.0, 1.3, 0.8, 1.0], 1.0);
        let b = quarter_cylinder(1.0, 2.0, [1.0, 0.9, 1.2, 1.0], 1.7);
        let off = |joined: &BSplineSurface| {
            let mut d = 0.0_f64;
            for i in 0..=40 {
                let u = 2.0 * f64::from(i) / 40.0;
                let piece = if u <= 1.0 { &a } else { &b };
                for v in [0.0, 0.25, 0.5, 1.0] {
                    let uv = Point2::new(u, v);
                    let want = piece.evaluate_point(uv).expect("piece");
                    d = d.max(joined.evaluate_point(uv).expect("joined").distance(want));
                }
            }
            d
        };
        let mut plain = b.copy();
        let averaged = a
            .copy()
            .join_surface(&mut plain, SurfParamType::U, 0.0)
            .expect("join");
        assert!(off(&averaged) > 1e-2, "{:e}", off(&averaged));
        let mut scaled = b.copy();
        scale_to_joint(&a, &mut scaled).expect("scale");
        let joined = a
            .copy()
            .join_surface(&mut scaled, SurfParamType::U, 0.0)
            .expect("join");
        assert!(off(&joined) < 1e-14, "{:e}", off(&joined));
        // the pieces' own scales match: nothing to do
        let mut same = quarter_cylinder(1.0, 2.0, [1.0, 0.9, 1.2, 1.0], 1.0);
        let before = same.copy();
        scale_to_joint(&a, &mut same).expect("scale");
        assert_eq!(same.control_points().ok(), before.control_points().ok());
    }

    /// An edge support's closed pipe has two feet at its seam (the edge's vertex azimuth); the
    /// first guess is the edge point at the fan's middle, also off the seam.
    #[test]
    fn an_edge_support_s_foot_guess_is_on_the_edge_at_the_fan_s_middle() {
        use crate::blend::edge_support::{edge_support, FanReach};
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;

        let k = Kernel::default();
        let frame = Axis2Placement::new(p(0.0, 0.0, 10.0), Vec3::X, Vec3::Y);
        let curve: Curve = Ellipse::create_canonical_circle(&k, &frame, 7.0, None, None)
            .unwrap()
            .into();
        let ivl = Extent1d::from_min_max(0.0, 360.0);
        let e = edge_support(
            &k,
            &curve,
            ivl,
            [Vec3::Z, Vec3::X],
            0.0,
            10.0,
            1e-9,
            FanReach::Normals,
        )
        .unwrap()
        .unwrap();
        let base = &e.surface;
        let domain = base.natural_uv_domain_with_nurb(&k).unwrap();
        let mid_v = 0.5 * (domain.min().y + domain.max().y);

        let seam = p(5.5, 0.0, 10.0);
        let feet = surface_global_point_solve(&k, base, None, &domain, seam, EFF_ZERO_SQ).unwrap();
        assert_eq!(feet.len(), 2);
        for foot in &feet {
            let on_edge = base.evaluate_point(&k, *foot).unwrap();
            assert!((on_edge - p(7.0, 0.0, 10.0)).length() < 1e-12);
        }
        assert!(((feet[0].x - feet[1].x).abs() - 1.0).abs() < 1e-12);
        let seam_guess = edge_support_guess(&k, base, Some(FanParameter::V), seam)
            .unwrap()
            .unwrap();
        let on_seam = base.evaluate_point(&k, seam_guess).unwrap();
        assert!((on_seam - p(7.0, 0.0, 10.0)).length() < 1e-12);
        assert_eq!(seam_guess.y, mid_v);

        let pnt = p(-5.5, 0.0, 10.0);
        let g = edge_support_guess(&k, base, Some(FanParameter::V), pnt)
            .unwrap()
            .unwrap();
        let on_edge = base.evaluate_point(&k, g).unwrap();
        assert!((on_edge - p(-7.0, 0.0, 10.0)).length() < 1e-12);
        assert_eq!(g.y, mid_v);
        let pipe: Surface = crate::surface::offset_surface::OffsetSurface::new(
            &k,
            e.offset,
            base.clone_for_evaluation().unwrap(),
            false,
            SS_UNKNOWN,
        )
        .unwrap()
        .into();
        let c = std::f64::consts::FRAC_1_SQRT_2;
        let off_pt = pipe.evaluate_point(&k, g).unwrap();
        assert!((off_pt - p(-7.0 - 10.0 * c, 0.0, 10.0 + 10.0 * c)).length() < 1e-12);
    }

    /// A plane has no edge support guess: the guess is only for a rail rolled onto an edge.
    #[test]
    fn a_face_has_no_edge_support_guess() {
        let k = Kernel::default();
        let g = edge_support_guess(&k, &plane(Vec3::Y), None, p(0.5, 0.5, 2.0)).unwrap();
        assert!(g.is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
