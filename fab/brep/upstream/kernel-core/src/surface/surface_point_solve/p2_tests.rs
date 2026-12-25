
    use super::*;
    use crate::geom::global_solver::SolutionRequested;
    use crate::geom::solution_array::ObjectKind;
    use crate::math::det;
    use crate::nurbs::math::CPoint;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Srf;

    impl SolutionObject for Srf {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Surface
        }
        fn natural_uv_domain(&self) -> Option<Extent2d> {
            Some(unit_dom())
        }
    }

    fn bilinear(twist: f64) -> Surface {
        Surface::from(
            BSplineSurface::create_bilinear_surface(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(1.0, 1.0, twist),
            )
            .unwrap(),
        )
    }

    fn unit_dom() -> Extent2d {
        Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0)
    }

    fn global<'s>(
        k: &Kernel,
        s: &'s Surface,
        op: SolverOperation,
        test: Point3,
    ) -> SurfPtGlobalSolver<'s> {
        SurfPtGlobalSolver::new(
            k,
            s,
            &unit_dom(),
            op,
            test,
            1e-6,
            None,
            SolutionRequested::Single,
        )
        .unwrap()
    }

    fn stepper<'s>(
        k: &'s Kernel,
        s: &'s Surface,
        test: Point3,
        uv: Point2,
        op: SolverOperation,
    ) -> SurfPtSolveStepper<'s> {
        SurfPtSolveStepper::new(k, s, &unit_dom(), test, uv, 1e-12, 1e-6, op).unwrap()
    }

    #[test]
    fn rough_and_polygon_guesses() {
        let k = Kernel::default();
        let s = bilinear(0.0);
        let mut g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(0.25, 0.75, 2.0),
        );
        let r = g.find_rough_guess(&k).unwrap();
        assert!((r.uv.x - 0.25).abs() < 1e-12 && (r.uv.y - 0.75).abs() < 1e-12);
        let p = g.find_polygon_guess(&k, (0, 0)).unwrap();
        assert!(!p.suspicious);
        assert_eq!(p.uv, r.uv);

        // a twisted bilinear surface with a test point far off its net: the grid
        // search still lands near the closest point
        let s = bilinear(0.8);
        let mut g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(0.9, 0.9, 0.7),
        );
        let r = g.find_rough_guess(&k).unwrap();
        assert!(r.uv.x > 0.5 && r.uv.y > 0.5);
    }

    /// A rational strip of `runs` straight runs stacked 5 apart in z and joined end to end by
    /// turns (weight 0.7), like the turns of a coil (#1164). Along a run the control points are
    /// 20 to 40 apart, staggered from one run to the next, and the inner ones sit 1.5 above the run, so
    /// the control net is off the surface between knots. Returns the surface and its domain.
    fn stacked_runs_strip(runs: usize) -> (Surface, Extent2d) {
        use crate::nurbs::b_spline_curve::p1::KnotType;
        use crate::nurbs::b_spline_surface::p1::{BSplineSurfaceForm, CanonicalSurfaceData};
        let sag = 1.5;
        let mut path: Vec<(f64, f64, f64)> = Vec::new();
        for r in 0..runs {
            let z = 5.0 * r as f64;
            let xs: Vec<f64> = if r % 2 == 0 {
                vec![0.0, 40.0, 80.0, 120.0, 160.0]
            } else {
                vec![160.0, 140.0, 100.0, 60.0, 20.0, 0.0]
            };
            let n = xs.len();
            for (i, x) in xs.into_iter().enumerate() {
                let zz = if i > 0 && i + 1 < n { z + sag } else { z };
                path.push((x, zz, 1.0));
            }
            if r + 1 < runs {
                let xt = if r % 2 == 0 { 170.0 } else { -10.0 };
                path.push((xt, z + 2.5, 0.7));
            }
        }
        let n = path.len();
        let mut pts = Vec::new();
        let mut w = Vec::new();
        for &(x, z, wt) in &path {
            for y in [0.0, 1.0] {
                pts.push(Point3::new(x, y, z));
                w.push(wt);
            }
        }
        let spans = n - 2;
        let knots: Vec<f64> = (0..=spans).map(|i| i as f64).collect();
        let mut mult = vec![1usize; spans + 1];
        mult[0] = 3;
        mult[spans] = 3;
        let s = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 2,
            v_degree: 1,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &mult,
            v_multiplicities: &[2, 2],
            u_knots: &knots,
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&w),
            uv_domain: None,
        })
        .unwrap();
        (
            Surface::from(s),
            Extent2d::from_bounds(0.0, 0.0, spans as f64, 1.0),
        )
    }

    /// #1164: on a rational surface whose control points are farther apart than its neighbouring
    /// parts, the nearest control point is on the wrong run. Upstream drops the control-net
    /// triangle guess for it, and from what is left (that control point's guess and the grid
    /// search's) the solve finds nothing at u = 0.8395; the triangle guess is kept and the point
    /// is found.
    #[test]
    fn a_point_solve_finds_the_point_on_stacked_runs() {
        let (s, dom) = stacked_runs_strip(4);
        let k = Kernel::default();
        let solve = |target: Point3| {
            s.global_point_solve(
                &k,
                Some(Srf),
                &dom,
                SolverOperation::Intersect,
                target,
                1e-6,
                None,
                SolutionRequested::All,
            )
            .unwrap()
        };
        let at = |u: f64| eval_point(&k, &s, Point2::new(u, 0.5), Point3::UNDEF).unwrap();
        let on_surface = |sol: &Solution<Srf>, target: Point3| {
            let uv = Point2::new(sol.start.param(0).unwrap(), sol.start.param(1).unwrap());
            let d = eval_point(&k, &s, uv, Point3::UNDEF)
                .unwrap()
                .distance(target);
            assert!(d < 1e-6, "{uv:?} is {d} from {target:?}");
        };

        // a point on the first run, inside the second span
        let target = at(0.8395);
        let found = solve(target);
        assert_eq!(found.len(), 1);
        on_surface(found.get(0).unwrap(), target);

        // every point along the strip is found, on the surface
        for i in 0..400 {
            let target = at(dom.u_interval().max() * (f64::from(i) + 0.5) / 400.0);
            let found = solve(target);
            assert_ne!(found.len(), 0, "lost the point at {target:?}");
            for j in 0..found.len() {
                on_surface(found.get(j).unwrap(), target);
            }
        }
    }

    #[test]
    fn refinements() {
        let k = Kernel::default();
        let s = bilinear(0.0);
        let mut g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(0.3, 0.6, 1.0),
        );
        // an interior point is not on a seam: the guess is refined in place
        let mut uv = Point2::new(0.5, 0.5);
        g.refine_guess(&k, &mut uv).unwrap();

        let mut best = BIG_DOUBLE;
        let mut guess = Point2::new(0.0, 0.0);
        g.refine_patch_by_grid(&k, &unit_dom(), 3, 1, &mut guess, &mut best)
            .unwrap();
        assert!((best - 1.0).abs() < 1e-12);

        let uv = g
            .refine_guess_by_grid(&k, Point2::new(0.9, 0.1), 1, 1)
            .unwrap();
        assert!(
            g.calc_func_val(&k, uv).unwrap() <= g.calc_func_val(&k, Point2::new(0.9, 0.1)).unwrap()
        );
    }

    #[test]
    fn planar_maximum_is_at_a_farthest_corner() {
        use crate::geom::vector3d::Vec3;
        use crate::surface::plane::Plane;

        let k = Kernel::default();
        for scale in [1e-8, 1.0, 1e8] {
            // Nonuniform scales and a noncentral query give a unique
            // farthest corner. The analytic plane is affine in u and v.
            let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
            let s = Surface::from(Plane::new(
                Point3::ZERO,
                Vec3::X,
                Vec3::Y,
                Vec2::new(2.0 * scale, 3.0 * scale),
                &domain,
            ));
            let point = Point3::new(0.5 * scale, 0.25 * scale, scale);
            let expected = (1.5_f64 * 1.5 + 2.75 * 2.75 + 1.0).sqrt() * scale;
            let tolerance = 1e-6 * scale;
            let mut g = SurfPtGlobalSolver::new(
                &k,
                &s,
                &domain,
                SolverOperation::Maximize,
                point,
                tolerance,
                None,
                SolutionRequested::Single,
            )
            .unwrap();
            let solutions = g.solve(&k, Some(Srf)).unwrap();
            assert_eq!(solutions.len(), 1);
            let sol = solutions.get(0).unwrap();
            assert_eq!(sol.start.param(0).unwrap(), 1.0);
            assert_eq!(sol.start.param(1).unwrap(), 1.0);
            assert!((sol.start.solution_value - expected).abs() <= tolerance);
            assert_eq!(sol.objects[0], Some(Srf));
            for (target, found) in [
                (expected - 2.0 * tolerance, true),
                (expected + 2.0 * tolerance, false),
            ] {
                let mut g = SurfPtGlobalSolver::new(
                    &k,
                    &s,
                    &domain,
                    SolverOperation::Maximize,
                    point,
                    tolerance,
                    Some(target),
                    SolutionRequested::Single,
                )
                .unwrap();
                assert_eq!(!g.solve(&k, Some(Srf)).unwrap().is_empty(), found);
            }
        }
    }

    #[test]
    fn seams_and_solve() {
        let k = Kernel::default();
        let s = bilinear(0.0);
        let mut g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(0.0, 0.5, 0.0),
        );
        let mut sol: Solution<Srf> = Solution::new();
        sol.num_variables = 2;
        sol.num_objects = 1;
        sol.objects[0] = Some(Srf);
        sol.start.parameters[0] = 0.0;
        sol.start.parameters[1] = 0.5;
        // an open surface: just the solution
        let sols = g.check_seams(&k, 1e-12, &sol, Some(Srf)).unwrap();
        assert_eq!(sols.len(), 1);

        let solved = g.solve(&k, Some(Srf)).unwrap();
        assert_eq!(solved.len(), 1);
        let solution = solved.get(0).unwrap();
        assert_eq!(solution.start.parameters[0], 0.0);
        assert_eq!(solution.start.parameters[1], 0.5);
        assert_eq!(solution.start.solution_value, 0.0);
        assert_eq!(solution.objects[0], Some(Srf));
    }

    #[test]
    fn stepper_norms_and_tests() {
        let k = Kernel::default();
        let s = bilinear(0.0);
        let mut st = stepper(
            &k,
            &s,
            Point3::new(0.5, 0.25, 2.0),
            Point2::new(0.25, 0.5),
            SolverOperation::Minimize,
        );
        assert_eq!(st.error_norm(ErrorNormType::F).unwrap(), -0.25);
        assert_eq!(st.error_norm(ErrorNormType::G).unwrap(), 0.25);
        assert_eq!(st.error_norm(ErrorNormType::SumAbs).unwrap(), 0.5);
        assert_eq!(st.error_norm(ErrorNormType::Sum).unwrap(), 0.0);
        assert_eq!(st.error_norm(ErrorNormType::Max).unwrap(), -0.25);
        assert_eq!(st.error_norm(ErrorNormType::MaxAbs).unwrap(), 0.25);
        assert_eq!(st.is_singular().unwrap(), (false, SurfParamType::Neither));
        assert!(!st.converged(&k, 1e-6).unwrap());

        // a Newton step on a plane lands on the foot point
        let mut next = SurfPtSolveStepper::copy_of(&k, &st);
        assert_eq!(
            next.step(&Kernel::default(), &mut st, false).unwrap(),
            TerminationReason::StillIterating
        );
        assert!((next.uv().x - 0.5).abs() < 1e-12 && (next.uv().y - 0.25).abs() < 1e-12);
        assert!(next.converged(&k, 1e-6).unwrap());
        assert!(next.converged_with(&k, false).unwrap());

        // pushing a boundary
        let mut b = stepper(
            &k,
            &s,
            Point3::new(2.0, 0.5, 0.0),
            Point2::new(1.0, 0.5),
            SolverOperation::Minimize,
        );
        assert_eq!(
            b.pushing_boundary(1e-9).unwrap(),
            (true, SurfParamType::UMax)
        );
        assert_eq!(
            b.converged_on_boundary(1e-9).unwrap(),
            (true, SurfParamType::UMax)
        );

        // snapping
        let mut sn = stepper(
            &k,
            &s,
            Point3::new(1.5, 0.5, 0.0),
            Point2::new(1.0 - 1e-4, 0.5),
            SolverOperation::Minimize,
        );
        assert!(sn.snap_to_boundaries(1e-3).unwrap());
        assert_eq!(sn.uv(), Point2::new(1.0, 0.5));
        assert!(!sn.snap_to_boundaries(1e-3).unwrap());
    }

    #[test]
    fn adjust_and_line_search() {
        let k = Kernel::default();
        let s = bilinear(0.3);
        let test = Point3::new(0.5, 0.5, 1.0);
        let prev = stepper(
            &k,
            &s,
            test,
            Point2::new(0.5, 0.5),
            SolverOperation::Minimize,
        );
        let mut this = SurfPtSolveStepper::copy_of(&k, &prev);
        this.set_uv(Point2::new(1.5, 0.5));
        let (adjusted, scale) = this.adjust_step(&k, &prev).unwrap();
        assert!(adjusted);
        assert!((scale - 0.5).abs() < 1e-12);
        assert_eq!(this.uv(), Point2::new(1.0, 0.5));
        assert_eq!(this.bound_hits_u(), 1);

        // no step, outside: clamped, SM_ERR
        let mut out = SurfPtSolveStepper::copy_of(&k, &prev);
        out.set_uv(Point2::new(1.5, 0.5));
        let prev_out = SurfPtSolveStepper::copy_of(&k, &out);
        assert!(out.adjust_step(&k, &prev_out).is_err());
        assert_eq!(out.uv(), Point2::new(1.0, 0.5));

        let mut prev = stepper(
            &k,
            &s,
            test,
            Point2::new(0.1, 0.1),
            SolverOperation::Minimize,
        );
        let mut this = SurfPtSolveStepper::copy_of(&k, &prev);
        this.set_uv(Point2::new(0.9, 0.9));
        let before = this.error_norm(ErrorNormType::Gap).unwrap();
        this.line_search(&k, &mut prev).unwrap();
        assert!(this.error_norm(ErrorNormType::Gap).unwrap() <= before);

        assert!(this
            .line_search_bracketted(&k, &mut prev, ErrorNormType::Gap)
            .is_err());
    }

    fn oob(s: &Surface) -> bool {
        match s.kind() {
            SurfaceKind::BSpline(b) => b.is_out_of_bounds_enabled(),
            _ => panic!("not a B-spline"),
        }
    }

    #[test]
    fn out_of_bounds_in_place_is_scoped_and_restored_on_error() {
        let s = bilinear(0.0);
        assert!(!oob(&s));
        let r = with_out_of_bounds_enabled_in_place(&s, || {
            assert!(oob(&s));
            // a nested scope sees the flag set and leaves it set
            let inner = with_out_of_bounds_enabled_in_place(&s, || Ok(oob(&s)));
            assert_eq!(inner.ok(), Some(true));
            assert!(oob(&s));
            Err::<(), _>(SolidError::sm_err("test"))
        });
        assert!(r.is_err());
        assert!(!oob(&s));
    }

    /// A helical band (#22991): a quadratic rail of radius 10, 100 degrees and 0.5 / 3.6 mm of
    /// rise a control point, and the rail moved 0.125 along the axis; its turns lie closer
    /// together than its control net's cells are wide.
    fn helical_band() -> Surface {
        let rail: Vec<Point3> = (0..36)
            .map(|i| {
                let a = f64::from(i) * 100f64.to_radians();
                Point3::new(
                    10.0 * det::cos(a),
                    10.0 * det::sin(a),
                    0.5 * a / std::f64::consts::TAU,
                )
            })
            .collect();
        let rows: Vec<Vec<CPoint>> = [0.0, 0.125]
            .into_iter()
            .map(|w| {
                rail.iter()
                    .map(|p| CPoint::from_point(Point3::new(p.x, p.y, p.z + w)))
                    .collect()
            })
            .collect();
        let v: Vec<f64> = [
            vec![0.0; 3],
            (1..34).map(f64::from).collect(),
            vec![34.0; 3],
        ]
        .concat();
        Surface::from(
            BSplineSurface::from_data(
                1,
                35,
                1,
                2,
                3,
                v.len() - 1,
                &rows,
                &[0.0, 0.0, 1.0, 1.0],
                &v,
            )
            .unwrap(),
        )
    }

    #[test]
    fn a_point_on_a_helical_band_drops_onto_its_own_turn() {
        let k = Kernel::default();
        let s = helical_band();
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        for i in 0..20 {
            let v = 15.0 + 3.6 * f64::from(i) / 19.0;
            let p = s.evaluate_point(&k, Point2::new(0.5, v)).unwrap();
            let found = s
                .global_point_solve::<crate::surface::surface::p4::NoObject>(
                    &k,
                    None,
                    &domain,
                    SolverOperation::Minimize,
                    p,
                    1e-5,
                    None,
                    SolutionRequested::All,
                )
                .unwrap();
            let nearest = found
                .as_slice()
                .iter()
                .map(|x| x.start.solution_value)
                .fold(f64::INFINITY, f64::min);
            assert!(nearest < 1e-9, "v {v}: {nearest}");
        }
    }

    #[test]
    fn a_point_on_a_transposed_helical_band_drops_onto_its_own_turn() {
        let k = Kernel::default();
        let rows: Vec<Vec<CPoint>> = (0..36)
            .map(|i| {
                let a = f64::from(i) * 100f64.to_radians();
                let p = Point3::new(
                    10.0 * det::cos(a),
                    10.0 * det::sin(a),
                    0.5 * a / std::f64::consts::TAU,
                );
                [0.0, 0.125]
                    .into_iter()
                    .map(|w| CPoint::from_point(Point3::new(p.x, p.y, p.z + w)))
                    .collect()
            })
            .collect();
        let u: Vec<f64> = [
            vec![0.0; 3],
            (1..34).map(f64::from).collect(),
            vec![34.0; 3],
        ]
        .concat();
        let s = Surface::from(
            BSplineSurface::from_data(
                35,
                1,
                2,
                1,
                u.len() - 1,
                3,
                &rows,
                &u,
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        for i in 0..20 {
            let u = 15.0 + 3.6 * f64::from(i) / 19.0;
            let p = s.evaluate_point(&k, Point2::new(u, 0.5)).unwrap();
            let found = s
                .global_point_solve::<crate::surface::surface::p4::NoObject>(
                    &k,
                    None,
                    &domain,
                    SolverOperation::Minimize,
                    p,
                    1e-5,
                    None,
                    SolutionRequested::All,
                )
                .unwrap();
            let nearest = found
                .as_slice()
                .iter()
                .map(|x| x.start.solution_value)
                .fold(f64::INFINITY, f64::min);
            assert!(nearest < 1e-9, "u {u}: {nearest}");
        }
    }

    /// The outline of #24997's part: a closed clamped cubic of eight Bezier spans (its seam at
    /// (30, 0)), extruded 25 along z.
    fn closed_outline_extrusion() -> Surface {
        let outline: [[f64; 2]; 25] = [
            [30.0, 0.0],
            [30.673825483413076, 5.32064353123241],
            [27.23978185386842, 11.828872446190253],
            [22.7, 15.1],
            [16.50571183334128, 19.563277609017522],
            [8.252855916670642, 18.0],
            [0.0, 18.0],
            [-8.252855916670642, 18.0],
            [-16.50571183334128, 19.563277609017522],
            [-22.7, 15.1],
            [-27.23978185386842, 11.828872446190253],
            [-30.673825483413076, 5.32064353123241],
            [-30.0, 0.0],
            [-29.330500117178946, -5.286487834579224],
            [-24.60570250002315, -9.400588676408523],
            [-19.7, -13.1],
            [-13.336278602242025, -17.898909636068662],
            [-6.668139301121012, -22.0],
            [0.0, -22.0],
            [6.668139301121012, -22.0],
            [13.336278602242025, -17.898909636068662],
            [19.7, -13.1],
            [24.60570250002315, -9.400588676408523],
            [29.330500117178946, -5.286487834579224],
            [30.0, 0.0],
        ];
        let rows: Vec<Vec<CPoint>> = outline
            .iter()
            .map(|p| {
                [0.0, 25.0]
                    .into_iter()
                    .map(|z| CPoint::from_point(Point3::new(p[0], p[1], z)))
                    .collect()
            })
            .collect();
        let inner: [f64; 7] = [
            1.0,
            2.3644462148286856,
            3.7288924296573707,
            4.72889242965737,
            5.72247296245332,
            7.011354564409313,
            8.300236166365305,
        ];
        let u: Vec<f64> = [
            vec![0.0; 4],
            inner.iter().flat_map(|&x| [x; 3]).collect(),
            vec![9.293816699161257; 4],
        ]
        .concat();
        Surface::from(
            BSplineSurface::from_data(
                24,
                1,
                3,
                1,
                u.len() - 1,
                3,
                &rows,
                &u,
                &[0.0, 0.0, 25.0, 25.0],
            )
            .unwrap(),
        )
    }

    /// #24997: a fillet drops onto its face over the face's domain extended past its ends. Past
    /// the seam of a closed clamped outline the extension curves back into the material, and a
    /// point 0.74 inside the rim near the seam lies 0.648 from it there (u -0.223). The net's
    /// extra starts (#22991) must not trade the face's own foot (u 9.075) for that one.
    #[test]
    fn a_drop_onto_a_face_keeps_its_foot_over_a_nearer_extension_past_the_seam() {
        let k = Kernel::default();
        let s = closed_outline_extrusion();
        let natural = s.natural_uv_domain_with_nurb(&k).unwrap();
        let extended = Extent2d::from_points(
            natural.min() - Vec2::new(1.0, 5.0),
            natural.max() + Vec2::new(1.0, 5.0),
        );
        let q = Point3::new(28.34122083966302, -3.011142800628438, 12.0);
        // the extension's minimum is there and nearer than the face
        let past = Point2::new(-0.223_252_126_830_970_7, 12.0);
        let on_extension = s.evaluate_point(&k, past).unwrap().distance(q);
        assert!(on_extension < 0.65, "{on_extension}");
        let drop = s
            .drop_point::<crate::surface::surface::p4::NoObject>(
                &k,
                q,
                &extended,
                &crate::surface::surface::p5::DropPointOptions::default(),
            )
            .unwrap();
        assert!(drop.success);
        let uv = drop.result_uv;
        let d = s.evaluate_point(&k, uv).unwrap().distance(q);
        assert!(
            natural.contains_point(uv, 1e-9),
            "foot {uv:?} off the face, {d} away"
        );
        assert!((d - 0.740_083_445).abs() < 1e-6, "foot {uv:?}: {d}");
    }

    /// A minimise that ends off a lazy analytic surface (a cylinder without its NURB) has no
    /// net to start from, so its check for a nearer net minimum must not make and keep the
    /// surface's NURB to read its natural domain: a solver built later tests whether the
    /// surface has one ([`Surface::stand_in_key_domain`]), and would take another path. (A
    /// whole [`SurfPtGlobalSolver::solve`] keeps the NURB anyway, from its rough guess, so
    /// the check is driven on its own.)
    #[test]
    fn a_nearer_net_minimum_off_a_lazy_cylinder_keeps_it_lazy() {
        use crate::geom::vector3d::Vec3;
        use crate::surface::cone::Cone;

        let k = Kernel::default();
        let s = Surface::from(Cone::new_cylinder_bounded(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            2.0,
            0.0,
            360.0,
            3.0,
            false,
            false,
            false,
        ));
        let lazy = |s: &Surface| match s.kind() {
            SurfaceKind::Cone(c) => c.rev().base().gw_nurb().is_none(),
            _ => unreachable!(),
        };
        assert!(lazy(&s));
        let domain = s.step_uv_domain();
        let mut g = SurfPtGlobalSolver::new(
            &k,
            &s,
            &domain,
            SolverOperation::Minimize,
            Point3::new(5.0, 0.3, 1.0),
            1e-6,
            None,
            SolutionRequested::Single,
        )
        .unwrap();
        // the solve's minimum, 3.009 off the cylinder
        let rough = Point2::new(0.131_533_722_591_194_22, 1.0);
        let mut found: Solution<Srf> = Solution::new();
        found.num_variables = 2;
        found.num_objects = 1;
        found.objects[0] = Some(Srf);
        found.start.parameters[0] = rough.x;
        found.start.parameters[1] = rough.y;
        found.start.solution_value = 3.008_991_914_547_277;
        let nearer = g
            .nearer_net_minimum(&k, Some(Srf), &[domain], rough, &found)
            .unwrap();
        assert!(nearer.is_none());
        assert!(lazy(&s), "the check kept a NURB on the cylinder");
    }

    #[test]
    fn near_singularity_trimmed_domain_stays_inside_domain() {
        let k = Kernel::default();
        // Bilinear surface `p(u, v) = (u, u * v, 0)` whose `u = 0` edge collapses to `(0, 0, 0)`.
        let s = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        // 1. Collapsed-pole test: guess lies inside `trimmed` near the singular `u = 0` pole while
        // the test point sits at `(0, -1e-13, 0)` where all `u = 0` values are identical within `tight_tol`.
        let trimmed = Extent2d::from_bounds(0.0, 0.7, 1.0, 1.0);
        let prev_uv = Point2::new(1e-9, 0.7001);
        let test = Point3::new(0.0, -1e-13, 0.0);
        let mut prev = SurfPtSolveStepper::new(
            &k,
            &s,
            &trimmed,
            test,
            prev_uv,
            1e-12,
            1e-6,
            SolverOperation::Minimize,
        )
        .unwrap();
        assert!(prev.is_singular().unwrap().0);
        let mut this = SurfPtSolveStepper::copy_of(&k, &prev);
        let _reason = this.step(&k, &mut prev, true).unwrap();
        assert!(
            trimmed.contains_point(this.uv(), 0.0),
            "near-singularity step escaped trimmed domain: {:?}",
            this.uv()
        );
        let d = s.evaluate_point(&k, this.uv()).unwrap().distance(test);
        assert!(
            d <= 1e-12,
            "unexpected pole distance {d}, uv={:?}",
            this.uv()
        );

        // 2. Non-pole test: when the true unconstrained closer point `(0.8, 0.56, 0)` lies outside
        // `trimmed_u = [0, 0.5] x [0.5, 1.0]`, distance-preserving fallback does not distort it beyond `tight_tol`.
        let trimmed_u = Extent2d::from_bounds(0.0, 0.5, 0.5, 1.0);
        let test_out = Point3::new(0.8, 0.56, 0.0);
        let srf_domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        let unconstrained = s
            .invert_point_near_singularity_for(&k, test_out, &srf_domain, prev_uv, 1e-12, false)
            .unwrap();
        let unconstrained_d = s
            .evaluate_point(&k, unconstrained.uv)
            .unwrap()
            .distance(test_out);
        let mut prev_out = SurfPtSolveStepper::new(
            &k,
            &s,
            &trimmed_u,
            test_out,
            prev_uv,
            1e-12,
            1e-6,
            SolverOperation::Minimize,
        )
        .unwrap();
        let mut this_out = SurfPtSolveStepper::copy_of(&k, &prev_out);
        let _ = this_out.step(&k, &mut prev_out, true).unwrap();
        let d_out = s
            .evaluate_point(&k, this_out.uv())
            .unwrap()
            .distance(test_out);
        assert!(
            d_out <= unconstrained_d + 1e-12,
            "domain fallback distorted distance: {d_out} > {unconstrained_d}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
