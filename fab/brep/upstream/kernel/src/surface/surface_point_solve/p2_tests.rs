
    use super::*;
    use crate::geom::global_solver::SolutionRequested;
    use crate::geom::solution_array::ObjectKind;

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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
