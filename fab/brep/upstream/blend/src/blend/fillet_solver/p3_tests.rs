
    use super::*;

    /// Fork 66b02de (`SplitAndTrimFilletSurface`: `SER( sIvl.Intersect(..) )`): two
    /// intervals that do not meet. Upstream drops the status and trims to an unset
    /// interval; the intersection's error is returned, as the fork does (WR-661).
    #[test]
    fn split_and_trim_returns_a_failed_intersect() {
        let a = Extent1d::from_min_max(0.0, 1.0);
        let b = Extent1d::from_min_max(2.0, 3.0);
        let expected = a.intersect(&b).unwrap_err();
        assert_eq!(
            trim_pair(BoundaryTrimmingType::Minimal, &a, &b).unwrap_err(),
            expected
        );
        // an overlap trims to the intersection
        let c = Extent1d::from_min_max(0.5, 3.0);
        let i = Extent1d::from_min_max(0.5, 1.0);
        assert_eq!(
            trim_pair(BoundaryTrimmingType::Minimal, &a, &c).unwrap(),
            Some((i, i))
        );
    }
    use crate::blend::fillet_custom_solver::{
        InitialValues, JacobianLoad, OffsetSurface, SurfaceId,
    };
    use crate::blend::fillet_geom::p1::FilletGeom;
    use crate::blend::fillet_solver::p1::OffsetSurfaceSlot;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as NlSurface;
    use crate::surface::offset_surface::SS_UNKNOWN;
    use crate::surface::surface::p1::evaluate_1st_derivatives;
    use crate::surface::volume::Volume;

    /// `origin + u du + v dv` over `[0, 1]^2`.
    fn patch(origin: [f64; 3], du: [f64; 3], dv: [f64; 3]) -> Surface {
        let pt = |s: f64, t: f64| {
            CPoint::new(
                origin[0] + s * du[0] + t * dv[0],
                origin[1] + s * du[1] + t * dv[1],
                origin[2] + s * du[2] + t * dv[2],
                NOW,
            )
        };
        let net = vec![
            vec![pt(0.0, 0.0), pt(0.0, 1.0)],
            vec![pt(1.0, 0.0), pt(1.0, 1.0)],
        ];
        let nl = NlSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("patch");
        Surface::from(BSplineSurface::from_nurb(nl, false))
    }

    const L: f64 = 2.0;
    const R: f64 = 0.2;

    /// The floor `(u L, v L, 0)` and the wall `(0, u L, v L)` (normals +z, +x).
    fn floor_and_wall() -> (Surface, Surface) {
        (
            patch([0.0; 3], [L, 0.0, 0.0], [0.0, L, 0.0]),
            patch([0.0; 3], [0.0, L, 0.0], [0.0, 0.0, L]),
        )
    }

    /// The runner's harness solver: offsets `R`, the offset/offset intersection.
    struct TestSolver {
        base: FilletSolver,
        ty: FilletSolverType,
        /// `SetupOffsetValues` fails (a law that cannot be evaluated), before it sets anything.
        setup_fails: bool,
        /// `PointOnPlaneSolve` fails after the assisted path clears the surface offsets.
        plane_solve_fails: bool,
        plane_solve_called: bool,
    }

    impl TestSolver {
        fn new(ty: FilletSolverType) -> Self {
            let k = Kernel::default();
            let (s0, s1) = floor_and_wall();
            let mut base = FilletSolver::new(1e-6, 0.1, 0.01);
            for (i, s) in [s0, s1].into_iter().enumerate() {
                let off = OffsetSurface::new(&k, R, s, SurfaceId::Free(i as u32), SS_UNKNOWN)
                    .expect("offset");
                base.set_surface(
                    i,
                    Some(OffsetSurfaceSlot {
                        key: i as u64,
                        surface: off,
                    }),
                )
                .expect("set");
            }
            Self {
                base,
                ty,
                setup_fails: false,
                plane_solve_fails: false,
                plane_solve_called: false,
            }
        }
    }

    impl FilletSolverOps for TestSolver {
        fn solver(&self) -> &FilletSolver {
            &self.base
        }
        fn solver_mut(&mut self) -> &mut FilletSolver {
            &mut self.base
        }
        fn solver_type(&self) -> Result<FilletSolverType> {
            Ok(self.ty)
        }
        fn constant_distance(&self) -> Result<f64> {
            Ok(R * 2.0f64.sqrt())
        }
        fn jacobian_size(&self) -> Result<usize> {
            Ok(4)
        }
        fn setup_offset_values(&mut self, _t: &TsectPnt, d: Option<&mut f64>) -> Result<()> {
            if self.setup_fails {
                return Err(SolidError::sm_err(
                    "test: the radius law cannot be evaluated",
                ));
            }
            for s in self.base.surfaces.iter_mut().flatten() {
                s.surface.set_offset_distance(R);
            }
            if let Some(d) = d {
                *d = R;
            }
            Ok(())
        }
        fn load_initial_values(
            &mut self,
            _k: &Kernel,
            _brep: Option<&mut Brep>,
            _do2: bool,
            _rail: usize,
            _s1: &mut OffsetSurface,
            _i1: usize,
            _ext: &mut ExtentNd,
            _per: &mut Vec<bool>,
            _guess: &mut Vec<f64>,
        ) -> Result<Option<InitialValues>> {
            Ok(None)
        }
        fn load_jacobian(
            &mut self,
            k: &Kernel,
            ne: &mut usize,
            np: &mut usize,
            load: &mut JacobianLoad<'_>,
            f: &mut [f64],
            jacobian: Option<&mut Matrix>,
        ) -> Result<bool> {
            let x = load.x;
            let eval = |i: usize, uv: Point2| {
                let mut s = self.base.surfaces[i].as_ref().unwrap().surface.clone();
                s.surface
                    .with_evaluator(|e| evaluate_1st_derivatives(k, e, uv, Side::Left, Side::Left))
            };
            let o1 = load.surf1_offset;
            let (p, pu, pv) = eval(0, Point2::new(x[o1], x[o1 + 1]))?;
            let (q, qu, qv) = eval(1, Point2::new(x[*np], x[*np + 1]))?;
            let d = p - q;
            f[*ne] = d.x;
            f[*ne + 1] = d.y;
            f[*ne + 2] = d.z;
            if let Some(j) = jacobian {
                for (i, (a, b, c, e)) in [
                    (pu.x, pv.x, qu.x, qv.x),
                    (pu.y, pv.y, qu.y, qv.y),
                    (pu.z, pv.z, qu.z, qv.z),
                ]
                .into_iter()
                .enumerate()
                {
                    j.set_at(*ne + i, o1, a)?;
                    j.set_at(*ne + i, o1 + 1, b)?;
                    j.set_at(*ne + i, *np, -c)?;
                    j.set_at(*ne + i, *np + 1, -e)?;
                }
            }
            load.surf2_offset = *np;
            *ne += 3;
            *np += 2;
            Ok(d.length() < 1e-12)
        }

        #[allow(clippy::too_many_arguments)]
        fn point_on_plane_solve(
            &mut self,
            k: &Kernel,
            brep: Option<&mut Brep>,
            plane_origin: Point3,
            plane_normal: Vec3,
            uv_domain1: &Extent2d,
            uv_domain2: &Extent2d,
            uv1: Point2,
            uv2: Point2,
            point: &mut TsectPnt,
        ) -> Result<bool> {
            self.plane_solve_called = true;
            if self.plane_solve_fails {
                return Err(SolidError::sm_err("test: plane solve failed"));
            }
            FilletSolver::point_on_plane_solve(
                self,
                k,
                brep,
                plane_origin,
                plane_normal,
                uv_domain1,
                uv_domain2,
                uv1,
                uv2,
                point,
            )
        }
    }

    /// The centre-line point at `y` (tangent +y).
    fn centre_point(y: f64) -> TsectPnt {
        let mut t = TsectPnt::new();
        *t.uv_pos_mut(SrfIndex::First) = Point2::new(R / L, y / L);
        *t.uv_pos_mut(SrfIndex::Second) = Point2::new(y / L, R / L);
        *t.uv_deriv_mut(SrfIndex::First) = Point2::new(0.0, 1.0 / L);
        *t.uv_deriv_mut(SrfIndex::Second) = Point2::new(1.0 / L, 0.0);
        *t.crv_pos_mut() = Vec3::new(R, y, R);
        *t.crv_deriv_mut() = Vec3::new(0.0, 1.0, 0.0);
        t
    }

    fn unit_domain() -> Extent2d {
        Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0)
    }

    fn step(ty: FilletSolverType, y: f64, step: f64) -> (Result<StepSolveOutcome>, f64, TsectPnt) {
        let (r, out, step, next) = step_flags(ty, y, step);
        (r.map(|()| out), step, next)
    }

    /// [`step`] with the flags kept on an error.
    fn step_flags(
        ty: FilletSolverType,
        y: f64,
        step: f64,
    ) -> (Result<()>, StepSolveOutcome, f64, TsectPnt) {
        step_with(TestSolver::new(ty), y, step)
    }

    fn step_with(
        mut fs: TestSolver,
        y: f64,
        mut step: f64,
    ) -> (Result<()>, StepSolveOutcome, f64, TsectPnt) {
        let k = Kernel::default();
        let mut next = TsectPnt::new();
        let mut out = StepSolveOutcome {
            found_good_point: true,
            clipped: true,
            boundary_hit: true,
        };
        let r = FilletSolver::step_solve(
            &mut fs,
            &k,
            None,
            &centre_point(y),
            &mut step,
            &unit_domain(),
            &unit_domain(),
            &mut next,
            &mut out,
        );
        (r, out, step, next)
    }

    #[test]
    fn step_solve_steps_along_the_centre_line() {
        let (r, s, next) = step(FilletSolverType::ConstRadius, 0.5, 0.3);
        let out = r.unwrap();
        assert!(
            out.found_good_point && !out.clipped && !out.boundary_hit,
            "{out:?}"
        );
        assert_eq!(s, 0.3);
        let uv0 = next.uv_pos(SrfIndex::First);
        let uv1 = next.uv_pos(SrfIndex::Second);
        assert!(
            (uv0.x - R / L).abs() < 1e-9 && (uv0.y - 0.8 / L).abs() < 1e-9,
            "{uv0:?}"
        );
        assert!(
            (uv1.x - 0.8 / L).abs() < 1e-9 && (uv1.y - R / L).abs() < 1e-9,
            "{uv1:?}"
        );
    }

    #[test]
    fn step_solve_zero_step_hits_the_boundary() {
        let (r, _, _) = step(FilletSolverType::ConstRadius, 0.5, 0.0);
        let out = r.unwrap();
        assert!(out.boundary_hit && !out.found_good_point);
    }

    #[test]
    fn step_solve_clipped_step_ends_on_the_domain_boundary() {
        for ty in [
            FilletSolverType::Unknown,
            FilletSolverType::ConstRadius,
            FilletSolverType::ConstDist,
        ] {
            let (r, s, next) = step(ty, 1.8, 0.5);
            let out = r.unwrap();
            assert!(out.found_good_point && out.clipped, "{ty:?} {out:?}");
            assert!(
                (next.uv_pos(SrfIndex::First).y - 1.0).abs() < 1e-9,
                "{ty:?}"
            );
            assert!((s - 0.2).abs() < 1e-6, "{ty:?} step {s}");
        }
    }

    #[test]
    fn step_solve_casts_to_the_variable_radius_solver_and_runs_the_plane_solve() {
        // a solver reporting SM_FS_VARIABLE_RADIUS without being one: upstream's
        // `(SmVariableRadiusFS*) this` cast is undefined, an input error here
        let (r, _, _) = step(FilletSolverType::VariableRadius, 1.8, 0.5);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        // the assisted kind's step ends in the (base) PointOnPlaneSolve, which the test
        // solver's equations satisfy on the clipped step
        let (r, _, _) = step(FilletSolverType::ConstRadiusAssisted, 1.8, 0.5);
        let out = r.unwrap();
        assert!(
            out.found_good_point && out.clipped && !out.boundary_hit,
            "{out:?}"
        );
    }

    #[test]
    fn step_solve_restores_assisted_offsets_when_plane_solve_fails() {
        let mut fs = TestSolver::new(FilletSolverType::ConstRadiusAssisted);
        fs.plane_solve_fails = true;
        let k = Kernel::default();
        let mut next = TsectPnt::new();
        let mut out = StepSolveOutcome::default();
        let mut step = 0.5;

        let result = FilletSolver::step_solve(
            &mut fs,
            &k,
            None,
            &centre_point(1.8),
            &mut step,
            &unit_domain(),
            &unit_domain(),
            &mut next,
            &mut out,
        );

        assert!(result.is_err());
        assert!(fs.plane_solve_called);
        for surface in fs.base.surfaces.iter().flatten() {
            assert_eq!(surface.surface.surface.offset_distance(), R);
        }
    }

    /// UB-252: a radius that `SetupOffsetValues` could not set is not stepped on. Upstream ignores
    /// the status (`SmFilletSolver.cpp:5254`) and goes on with the radius unset; the fork returns
    /// the failure (tangency-labs/smlib@9a12ad7, tangency-labs/solidcore#458), and so does the
    /// port. Run in the clipped branch, where the call sits.
    #[test]
    fn step_solve_returns_a_failed_setup_of_the_offsets() {
        for ty in [
            FilletSolverType::Unknown,
            FilletSolverType::ConstRadius,
            FilletSolverType::ConstDist,
            FilletSolverType::VariableRadius,
        ] {
            let mut fs = TestSolver::new(ty);
            fs.setup_fails = true;
            let (r, out, _, next) = step_with(fs, 1.8, 0.5);
            let e = r.expect_err(&format!("{ty:?}: a failed setup is a failed step"));
            assert!(
                !e.is_unported(),
                "{ty:?}: the setup's own failure, not a deferral: {e:?}"
            );
            assert!(
                out.clipped && !out.found_good_point,
                "{ty:?}: nothing found after the failure: {out:?}"
            );
            assert_eq!(
                next.uv_pos(SrfIndex::First),
                TsectPnt::new().uv_pos(SrfIndex::First),
                "{ty:?}: no point stored"
            );
        }
    }

    #[test]
    fn step_solve_keeps_the_flags_set_before_a_failure() {
        // the flags start reset; the clip is recorded and the plane solve succeeds
        let (r, out, _, _) = step_flags(FilletSolverType::ConstRadiusAssisted, 1.8, 0.5);
        assert!(r.is_ok(), "{r:?}");
        assert!(
            out.clipped && out.found_good_point && !out.boundary_hit,
            "{out:?}"
        );
        // the variable-radius cast fails after the clip, before any point is found
        let (r, out, _, _) = step_flags(FilletSolverType::VariableRadius, 1.8, 0.5);
        assert!(r.is_err(), "{r:?}");
        assert!(
            out.clipped && !out.found_good_point && !out.boundary_hit,
            "{out:?}"
        );
    }

    #[test]
    fn find_fillet_tsect_pnt_solves_on_the_plane() {
        let k = Kernel::default();
        let mut fs = TestSolver::new(FilletSolverType::ConstRadius);
        let (s0, s1) = floor_and_wall();
        let mut t = TsectPnt::new();
        let r = find_fillet_tsect_pnt(
            &mut fs,
            &k,
            None,
            &s0,
            &s1,
            Vec3::new(R, 1.0, R),
            Vec3::new(0.0, 1.0, 0.0),
            &mut t,
        );
        // the base PointOnPlaneSolve finds the ball on the plane; the trace direction is
        // stored after it
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(t.crv_deriv(), Vec3::new(0.0, 1.0, 0.0));
    }

    #[test]
    fn find_fillet_tsect_pnt_accepts_face_owned_surfaces() {
        use solidcore_kernel::geom::assert_array::labels::FACE_TYPE;
        use solidcore_kernel::geom::attribute::ObjectKey;
        use solidcore_kernel::geom::object::ObjectRef;

        let (mut s0, mut s1) = floor_and_wall();
        for (i, s) in [&mut s0, &mut s1].into_iter().enumerate() {
            s.set_owner(Some(ObjectRef {
                type_code: FACE_TYPE,
                key: ObjectKey(i as u64 + 1),
            }));
            s.set_owner_zone_tol_3d(Some(1e-5));
        }
        for doing_boolean in [false, true] {
            let mut k = Kernel::default();
            k.context.set_doing_boolean(doing_boolean);
            let mut fs = TestSolver::new(FilletSolverType::ConstRadius);
            let mut t = TsectPnt::new();
            let r = find_fillet_tsect_pnt(
                &mut fs,
                &k,
                None,
                &s0,
                &s1,
                Vec3::new(R, 1.0, R),
                Vec3::new(0.0, 1.0, 0.0),
                &mut t,
            );
            assert!(r.is_ok(), "doing_boolean={doing_boolean}: {r:?}");
            assert_eq!(t.crv_deriv(), Vec3::new(0.0, 1.0, 0.0));
        }
    }

    #[test]
    fn other_fillet_corner_needs_the_executive() {
        // no executive: GetFilletExecutive() is dereferenced upstream
        let fs = FilletSolver::new(1e-6, 0.1, 0.01);
        let r = fs.other_fillet_corner(
            &Brep::new(),
            None,
            &crate::blend::fillet_geom::p3::NoCorners,
        );
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        // with one, the executive's corner of a missing vertex is NULL
        let mut fs = fs;
        fs.executive = Some(crate::blend::fillet_solver::p1::FilletExecutiveRef);
        let r = fs.other_fillet_corner(
            &Brep::new(),
            None,
            &crate::blend::fillet_geom::p3::NoCorners,
        );
        assert_eq!(r, Ok(None));
    }

    /// Resolves every handle to the one rail curve.
    struct OneCurve(Curve);

    impl ClassGeometry<EntityRef> for OneCurve {
        fn curve(&self, _o: EntityRef) -> Option<&Curve> {
            Some(&self.0)
        }
        fn surface(&self, _o: EntityRef) -> Option<&Surface> {
            None
        }
        fn volume(&self, _o: EntityRef) -> Option<&Volume> {
            None
        }
        fn point(&self, _o: EntityRef) -> Option<Point3> {
            None
        }
    }

    fn line(a: [f64; 3], b: [f64; 3]) -> Curve {
        Curve::from(
            BSplineCurve::create_line_segment(3, Vec3::from_array(a), Vec3::from_array(b))
                .expect("line"),
        )
    }

    /// A geometry with two rails classified by `classes` (`(t0, t1, mid class)` each).
    fn geometry_with_rails(
        k: &Kernel,
        classes: [&[(f64, f64, PointClassType)]; 2],
    ) -> (FilletBrep, FilletGeomId, Curve) {
        let mut fb = FilletBrep::new();
        let curve = line([0.0; 3], [1.0, 0.0, 0.0]);
        let mut geom = FilletGeom::new(k, None, FilletGeomType::Default).expect("geom");
        geom.set_fillet_surface(Some(patch([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])));
        for (which, cls) in classes.into_iter().enumerate() {
            let v0 = fb.brep_mut().add_vertex(Vec3::new(0.0, 0.0, 0.0)).unwrap();
            let v1 = fb.brep_mut().add_vertex(Vec3::new(1.0, 0.0, 0.0)).unwrap();
            let rail = fb.new_fillet_edge(v0, v1, None).unwrap();
            fb.brep_mut().edge_mut(rail).unwrap().curve = Some(curve.clone());
            let mut cc = CurveClassification::with_curve_interval(
                k,
                EntityRef::Edge(rail),
                Extent1d::from_min_max(0.0, 1.0),
                1e-6,
            );
            cc.set_size(k, cls.len()).unwrap();
            for (i, &(t0, t1, mid)) in cls.iter().enumerate() {
                let ci = cc.at_mut(i).unwrap();
                ci.set_interval(&Extent1d::from_min_max(t0, t1));
                ci.mid.set_class_object(mid, Some(EntityRef::Edge(rail)));
            }
            fb.fillet_edge_mut(rail)
                .unwrap()
                .set_indexed_curve_class(Some(&cc))
                .unwrap();
            geom.set_rail(which, Some(rail));
        }
        let g = fb.add_geom(geom);
        (fb, g, curve)
    }

    #[test]
    fn split_and_trim_deletes_a_surface_without_overlapping_good_intervals() {
        let k = Kernel::default();
        let face = PointClassType::Face;
        let out = PointClassType::Nothing;
        let (mut fb, g, curve) = geometry_with_rails(
            &k,
            [
                &[(0.0, 0.4, face), (0.4, 1.0, out)],
                &[(0.0, 0.5, out), (0.5, 1.0, face)],
            ],
        );
        let mut fs = FilletSolver::new(1e-6, 0.1, 0.01);
        fs.fillet_geoms.push(g);
        fs.split_and_trim_fillet_surface(
            &k,
            &mut fb,
            &OneCurve(curve),
            0,
            BoundaryTrimmingType::Minimal,
            [&Brep::new(), &Brep::new()],
        )
        .unwrap();
        assert!(fb.geom(g).unwrap().fillet_surface.is_none());
    }

    #[test]
    fn split_and_trim_splits_overlapping_good_intervals() {
        let k = Kernel::default();
        let face = PointClassType::Face;
        let (mut fb, g, curve) = geometry_with_rails(
            &k,
            [&[(0.0, 0.6, face)], &[(0.2, 1.0, PointClassType::Edge)]],
        );
        let mut fs = FilletSolver::new(1e-6, 0.1, 0.01);
        fs.fillet_geoms.push(g);
        let r = fs.split_and_trim_fillet_surface(
            &k,
            &mut fb,
            &OneCurve(curve),
            0,
            BoundaryTrimmingType::Maximal,
            [&Brep::new(), &Brep::new()],
        );
        // SplitFilletGeom (wired to blend.fillet_geom_p1 on main) reaches the geometry's
        // rail vertex uses, which this fixture's rails do not have: an upstream error
        let e = r.unwrap_err();
        assert_eq!(
            e.operation(),
            "blend::fillet_geom::p1::FilletBrep::rail_vertexuse",
            "{e:?}"
        );
        assert!(e.upstream_status().is_some(), "{e:?}");
        assert!(fb.geom(g).unwrap().fillet_surface.is_some());
    }

    #[test]
    fn split_and_trim_needs_rail_classifications() {
        let k = Kernel::default();
        let (mut fb, g, curve) = geometry_with_rails(&k, [&[], &[]]);
        let rail = fb.geom(g).unwrap().rail(1).unwrap();
        fb.fillet_edge_mut(rail).unwrap().curve_class = None;
        let mut fs = FilletSolver::new(1e-6, 0.1, 0.01);
        fs.fillet_geoms.push(g);
        let r = fs.split_and_trim_fillet_surface(
            &k,
            &mut fb,
            &OneCurve(curve),
            0,
            BoundaryTrimmingType::None,
            [&Brep::new(), &Brep::new()],
        );
        let e = r.unwrap_err();
        assert!(
            matches!(e.blend_failure(), Some(BlendFailure::Defect { .. })),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
    }

    #[test]
    fn refine_rail_curve_classification_reports_unrefinable_intervals() {
        let k = Kernel::default();
        let face = PointClassType::Face;
        let (fb, g, _) = geometry_with_rails(
            &k,
            [
                &[(0.0, 0.3, face), (0.3, 0.31, face), (0.31, 1.0, face)],
                &[],
            ],
        );
        let rail = fb.geom(g).unwrap().rail(0).unwrap();
        let mut cc = fb.fillet_edge(rail).unwrap().curve_class.clone().unwrap();
        let mut fs = FilletSolver::new(1e-6, 0.1, 0.01);
        let mut target = Brep::new();
        // interval 1 does not classify to an edge at either end; interval 3 is the
        // interval count
        let r = refine_rail_curve_classification_scoped(
            &mut fs,
            &k,
            &mut target,
            &fb,
            0,
            &[1, 2, 2],
            rail,
            &mut cc,
        );
        let e = r.unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::Solver(
                SolverFailure::ShortIntervalsNotRemoved { count: 3 }
            )),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(cc.size(), 3);
    }

    #[test]
    fn calc_rail_x_edge_needs_an_edge_use_on_the_rail_face() {
        let k = Kernel::default();
        let (mut fb, g, _) = geometry_with_rails(&k, [&[], &[]]);
        let rail = fb.geom(g).unwrap().rail(0).unwrap();
        let v = fb.brep_mut().add_vertex(Vec3::new(0.0, 0.0, 0.0)).unwrap();
        let mut target = Brep::new();
        let a = target.add_vertex(Vec3::new(0.0, 0.0, 0.0)).unwrap();
        let b = target.add_vertex(Vec3::new(1.0, 0.0, 0.0)).unwrap();
        let side = target.add_edge(a, b).unwrap();
        let mut fs = FilletSolver::new(1e-6, 0.1, 0.01);
        let r = calc_rail_x_edge(&mut fs, &k, &mut target, &mut fb, v, g, 0, rail, side, None);
        let e = r.unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::Solver(SolverFailure::SideEdgeNotOnRailFace)),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
    }

    #[test]
    fn process_full_roll_over_needs_the_solver_edge_use() {
        struct NoOwnership;
        impl RailOwnership for NoOwnership {
            fn edge_owner(
                &self,
                _: EdgeId,
            ) -> Result<(
                crate::geom::object::ObjectRef,
                Option<crate::geom::object::ObjectRef>,
            )> {
                Err(invalid("unexpected owner lookup"))
            }
            fn owner_changed(
                &mut self,
                _: &mut Curve,
                _: crate::curve::curve::p2::OwnerChange,
            ) -> Result<()> {
                Err(invalid("unexpected owner notification"))
            }
        }
        let k = Kernel::default();
        let (mut fb, g, _) = geometry_with_rails(&k, [&[], &[]]);
        let mut fs = FilletSolver::new(1e-6, 0.1, 0.01);
        fs.fillet_geoms.push(g);
        let mut target = Brep::new();
        let r = fs.process_full_roll_over(&k, &mut target, &mut fb, g, 0, &mut NoOwnership);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
    }

    /// tangency-labs/solidcore#3486: the law's station of a point past an edge's end runs on
    /// along the end's tangent, as upstream's `LoadInitialValues` takes it, instead of stopping
    /// at the end with the foot a B-spline's point solve finds there. A foot inside the edge
    /// stands. The edge is the segment from the origin to (0, 0, 10) as a B-spline, so the
    /// station of a point at height z is where z lies along the segment's parameter interval.
    #[test]
    fn law_station_runs_on_along_the_end_tangent_past_a_b_spline_edge() {
        let k = Kernel::default();
        let edge = Curve::from(
            BSplineCurve::create_line_segment(
                3,
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, 0.0, 10.0),
            )
            .unwrap(),
        );
        let ivl = edge.natural_interval();
        let (lo, hi) = (ivl.min(), ivl.max());
        let at_height = |z: f64| lo + z / 10.0 * (hi - lo);
        // a point past each end, given the foot at that end, and a point beside the edge,
        // given its own foot
        for (z, foot) in [(15.0, hi), (-5.0, lo), (5.0, at_height(5.0))] {
            let station = law_station(&k, &edge, foot, Point3::new(1.0, 0.0, z)).unwrap();
            assert!(
                (station - at_height(z)).abs() < 1e-9,
                "z {z}: station {station}, not {}",
                at_height(z)
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
