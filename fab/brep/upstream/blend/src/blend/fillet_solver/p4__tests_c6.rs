
    use super::*;
    use crate::blend::fillet_custom_solver::{ConstantRadiusAssistedFs, SurfaceId};
    use crate::intersect::surface_intersector::p1::IntersectionPointType;
    use crate::math::det;
    use crate::nurbs::b_spline_surface::BSplineSurface;

    fn bilinear(p: [[f64; 3]; 4]) -> Surface {
        let [a, b, c, d] = p.map(Vec3::from);
        Surface::from(BSplineSurface::create_bilinear_surface(a, b, c, d).unwrap())
    }

    fn xy(z: f64) -> Surface {
        bilinear([[0.0, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z], [1.0, 1.0, z]])
    }

    /// The XZ plane, `u` along z and `v` along x (normal +y).
    fn xz() -> Surface {
        bilinear([
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 1.0],
        ])
    }

    fn solver(k: &Kernel, a: &Surface, b: &Surface) -> ConstantRadiusAssistedFs {
        ConstantRadiusAssistedFs::from_parts(
            0.001,
            0.5,
            0.03,
            [0.25, 0.5],
            [
                Some(OffsetSurface::new(k, 0.25, a.clone(), SurfaceId::Free(0), 0).unwrap()),
                Some(OffsetSurface::new(k, 0.5, b.clone(), SurfaceId::Free(1), 0).unwrap()),
            ],
            [1.0, 1.0],
            [None, None],
        )
    }

    /// Constant radius solver with `OffsetRadiiCanChange() == TRUE` (finite differences).
    struct Variable(ConstantRadiusAssistedFs);

    impl FilletSolverOps for Variable {
        fn solver(&self) -> &FilletSolver {
            &self.0.solver
        }
        fn solver_mut(&mut self) -> &mut FilletSolver {
            &mut self.0.solver
        }
        fn setup_offset_values(
            &mut self,
            tsect: &TsectPnt,
            offset_dist: Option<&mut f64>,
        ) -> Result<()> {
            FilletSolverOps::setup_offset_values(&mut self.0, tsect, offset_dist)
        }
    }

    fn dom() -> Extent2d {
        Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0)
    }

    fn run(
        ops: &mut dyn FilletSolverOps,
        k: &Kernel,
        dir: f64,
        point: &mut TsectPnt,
        previous: Option<&TsectPnt>,
    ) -> Result<()> {
        let uv = [Point2::new(0.5, 0.25), Point2::new(0.25, 0.5)];
        FilletSolver::compute_point_values(ops, k, uv, &dom(), &dom(), dir, point, previous)
    }

    #[test]
    fn crossing_point_constant_radius() {
        let k = Kernel::default();
        let (a, b) = (xy(0.0), xz());
        let mut fs = solver(&k, &a, &b);
        for dir in [1.0, -1.0] {
            let mut p = TsectPnt::new();
            run(&mut fs, &k, dir, &mut p, None).unwrap();
            assert_eq!(p.point_type, IntersectionPointType::Crossing);
            // n0 = +z, n1 = +y: (z x y) * dir = -x * dir
            assert_eq!(p.curve_pv[1], Vec3::new(-dir, 0.0, 0.0));
            assert_eq!(p.curve_pv[0], p.surface_pv[0][0][0]);
            // uv tangent on surface 0 (du = x) is (-dir, 0)
            assert!((p.uv_curve_pv[0][1].x + dir).abs() < 1e-12);
            assert!(p.uv_curve_pv[0][1].y.abs() < 1e-12);
        }
    }

    #[test]
    fn tangent_without_previous_returns_early() {
        let k = Kernel::default();
        let (a, b) = (xy(0.0), xy(1.0));
        let mut fs = solver(&k, &a, &b);
        let mut p = TsectPnt::new();
        run(&mut fs, &k, 1.0, &mut p, None).unwrap();
        assert_eq!(p.point_type, IntersectionPointType::TangentPoint);
        assert_eq!(p.curve_pv[1], Vec3::new(0.0, 0.0, 0.0));
    }

    #[test]
    fn tangent_with_zero_previous_derivative_fails_unitize() {
        let k = Kernel::default();
        let (a, b) = (xy(0.0), xy(1.0));
        let mut fs = solver(&k, &a, &b);
        let prev = TsectPnt::new();
        let mut prev = prev;
        *prev.crv_deriv_mut() = Vec3::new(0.0, 0.0, 0.0);
        let mut p = TsectPnt::new();
        let err = run(&mut fs, &k, 1.0, &mut p, Some(&prev)).unwrap_err();
        assert!(matches!(err, SolidError::InvalidInput { .. }));
        // upstream's Unitize leaves (0, 0, 1)
        assert_eq!(p.curve_pv[1], Vec3::Z);
        assert_eq!(p.point_type, IntersectionPointType::TangentPoint);
    }

    #[test]
    fn tangent_with_previous_reaches_step_solve() {
        let k = Kernel::default();
        let (a, b) = (xy(0.0), xy(1.0));
        let mut fs = solver(&k, &a, &b);
        let mut prev = TsectPnt::new();
        *prev.crv_deriv_mut() = Vec3::new(0.0, 3.0, 0.0);
        let mut p = TsectPnt::new();
        // StepSolve (blend.fillet_solver_p3) finds no step on these planes: SM_ERR
        let err = run(&mut fs, &k, 1.0, &mut p, Some(&prev)).unwrap_err();
        assert_eq!(err.upstream_status(), Some(1001), "{err:?}");
        assert_eq!(p.curve_pv[1], Vec3::new(0.0, 1.0, 0.0));
    }

    #[test]
    fn variable_radius_crossing_reaches_step_solve() {
        let k = Kernel::default();
        let (a, b) = (xy(0.0), xz());
        let mut fs = Variable(solver(&k, &a, &b));
        let mut p = TsectPnt::new();
        // StepSolve rejects the test solver's Jacobian size
        let err = run(&mut fs, &k, 1.0, &mut p, None).unwrap_err();
        assert!(matches!(err, SolidError::InvalidInput { .. }), "{err:?}");
    }

    /// `Variable` that records the finite-difference solves' first guesses
    /// (`load_initial_values`) and makes the solve after the first guess find nothing.
    struct Probe {
        inner: Variable,
        guesses: Vec<Vec<f64>>,
    }

    impl FilletSolverOps for Probe {
        fn solver(&self) -> &FilletSolver {
            self.inner.solver()
        }
        fn solver_mut(&mut self) -> &mut FilletSolver {
            self.inner.solver_mut()
        }
        fn setup_offset_values(
            &mut self,
            tsect: &TsectPnt,
            offset_dist: Option<&mut f64>,
        ) -> Result<()> {
            self.inner.setup_offset_values(tsect, offset_dist)
        }
        fn jacobian_size(&self) -> Result<usize> {
            Ok(4)
        }
        fn load_jacobian(
            &mut self,
            k: &Kernel,
            num_equations: &mut usize,
            num_parameters: &mut usize,
            load: &mut crate::blend::fillet_custom_solver::JacobianLoad<'_>,
            f: &mut [f64],
            jacobian: Option<&mut crate::geom::matrix::Matrix>,
        ) -> Result<bool> {
            let found = FilletSolverOps::load_jacobian(
                &mut self.inner.0,
                k,
                num_equations,
                num_parameters,
                load,
                f,
                jacobian,
            )?;
            if self.guesses.len() == 1 {
                // no root: the first solve ends without a point
                for v in f.iter_mut() {
                    *v += 1.0;
                }
            }
            Ok(found)
        }
        fn load_initial_values(
            &mut self,
            _k: &Kernel,
            _brep: Option<&mut Brep>,
            _do_surf2_calcs: bool,
            _rail_index: usize,
            _surface1: &mut OffsetSurface,
            _surface1_index: usize,
            _intervals: &mut crate::geom::extent1d::ExtentNd,
            _periodicities: &mut Vec<bool>,
            guess_t: &mut Vec<f64>,
        ) -> Result<Option<crate::blend::fillet_custom_solver::InitialValues>> {
            self.guesses.push(guess_t.clone());
            Ok(None)
        }
    }

    /// WR-456 (#1181, #2338): after a failed small forward step (1e-5) the retry steps by
    /// the bigger step (1e-3), not by the small one again as upstream does.
    #[test]
    fn bigger_step_retry_uses_the_bigger_step() {
        let (a, b) = (xy(0.0), xz());
        let k = Kernel::default();
        let mut ops = Probe {
            inner: Variable(solver(&k, &a, &b)),
            guesses: Vec::new(),
        };
        let mut p = TsectPnt::new();
        let r = run(&mut ops, &k, 1.0, &mut p, None);
        assert!(ops.guesses.len() >= 2, "{r:?} {:?}", ops.guesses);
        // how far each of the first two guesses lies from the point's uv
        let from = |g: &[f64]| det::hypot(g[0] - 0.5, g[1] - 0.25);
        let (first, retry) = (from(&ops.guesses[0]), from(&ops.guesses[1]));
        assert!(first > 0.0 && first < 1.0e-4, "{first}");
        assert!((retry / first - 100.0).abs() < 1.0e-6, "{}", retry / first);
    }

    /// #1173 (ND-3): the first finite-difference guess lies one step from the point, and
    /// the step is the point's own: `1e-3` at a tangent point, `1e-5` at a crossing,
    /// whichever points the same kernel evaluated before. One kernel evaluates a crossing,
    /// a tangent point, then each again, and a second kernel the other order: every
    /// crossing steps alike and every tangent point steps alike, a hundred times further.
    #[test]
    fn the_step_is_the_points_own_whatever_the_kernel_evaluated_before() {
        let (floor, wall, lid) = (xy(0.0), xz(), xy(1.0));
        let mut prev = TsectPnt::new();
        *prev.crv_deriv_mut() = Vec3::new(0.0, 3.0, 0.0);
        // distance of the first guess from the point's uv: a tangent point (the floor
        // against the lid) or a crossing (the floor against the wall)
        let first_guess = |k: &Kernel, tangent: bool| {
            let (other, previous) = if tangent {
                (&lid, Some(&prev))
            } else {
                (&wall, None)
            };
            let mut ops = Probe {
                inner: Variable(solver(k, &floor, other)),
                guesses: Vec::new(),
            };
            let mut p = TsectPnt::new();
            let _ = run(&mut ops, k, 1.0, &mut p, previous);
            assert_eq!(p.point_type == IntersectionPointType::TangentPoint, tangent);
            let g = ops.guesses.first().expect("a finite-difference solve ran");
            det::hypot(g[0] - 0.5, g[1] - 0.25)
        };
        let k = Kernel::default();
        let crossing = first_guess(&k, false);
        let tangent = first_guess(&k, true);
        assert!(crossing > 0.0 && crossing < 1.0e-4, "{crossing}");
        assert!(
            (tangent / crossing - 100.0).abs() < 1.0e-6,
            "{tangent} {crossing}"
        );
        assert_eq!(first_guess(&k, false), crossing);
        assert_eq!(first_guess(&k, true), tangent);
        // the other order, on a kernel of its own
        let k = Kernel::default();
        assert_eq!(first_guess(&k, true), tangent);
        assert_eq!(first_guess(&k, false), crossing);
    }

    #[test]
    fn base_solver_setup_offset_values_fails() {
        // SmFilletSolver::SetupOffsetValues (base) returns SM_ERR through
        // ComputeSurfaceValues' SER
        let k = Kernel::default();
        let mut solver = FilletSolver::new(1.0e-5, 0.01, 0.01);
        let mut p = TsectPnt::new();
        let e = run(&mut solver, &k, 1.0, &mut p, None).unwrap_err();
        assert!(!e.is_unported());
        assert_eq!(
            e,
            SolidError::blend_solver(
                "blend::fillet_solver::p1",
                SolverFailure::BaseSolverMethod(
                    crate::error::blend::BaseSolverMethod::SetupOffsetValues
                )
            )
        );
    }

    #[test]
    fn unitize_matches_upstream_in_place() {
        let mut v = Vec3::new(0.0, 3.0, 4.0);
        c6_unitize(&mut v).unwrap();
        assert_eq!(v, Vec3::new(0.0, 0.6, 0.8));
        let mut z = Vec3::new(1e-13, 0.0, 0.0);
        assert!(matches!(
            c6_unitize(&mut z),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(z, Vec3::Z);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
