
    use super::*;
    use crate::blend::fillet_custom_solver::{OffsetSurface, SurfaceId};
    use crate::intersect::adv_surface_intersector::NoSurfaceHandle;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::surface::offset_surface::SS_UNKNOWN;

    fn bilinear(p: [[f64; 3]; 4]) -> Surface {
        let [a, b, c, d] = p.map(Vec3::from);
        Surface::from(BSplineSurface::create_bilinear_surface(a, b, c, d).unwrap())
    }

    fn solver(a: &Surface, b: &Surface) -> ConstantRadiusAssistedFs {
        let k = Kernel::default();
        ConstantRadiusAssistedFs::from_parts(
            0.001,
            0.5,
            0.03,
            [1.0, 2.0],
            [
                Some(
                    OffsetSurface::new(&k, 1.0, a.clone(), SurfaceId::Free(0), SS_UNKNOWN).unwrap(),
                ),
                Some(
                    OffsetSurface::new(&k, -2.0, b.clone(), SurfaceId::Free(1), SS_UNKNOWN)
                        .unwrap(),
                ),
            ],
            [1.0, -1.0],
            [None, None],
        )
    }

    fn pnt(uv0: [f64; 2], uv1: [f64; 2], d: [f64; 3], t: f64) -> TsectPnt {
        let mut p = TsectPnt::new();
        p.point_type = IntersectionPointType::Crossing;
        *p.uv_pos_mut(SrfIndex::First) = Point2::new(uv0[0], uv0[1]);
        *p.uv_pos_mut(SrfIndex::Second) = Point2::new(uv1[0], uv1[1]);
        *p.uv_deriv_mut(SrfIndex::First) = Vec2::new(1.0, 0.0);
        *p.uv_deriv_mut(SrfIndex::Second) = Vec2::new(1.0, 0.0);
        *p.crv_pos_mut() = Vec3::new(uv0[0], 0.0, 0.0);
        *p.crv_deriv_mut() = Vec3::from(d);
        p.curve_parameter = t;
        p
    }

    fn surfaces() -> (Surface, Surface) {
        (
            bilinear([
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
            ]),
            bilinear([
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 1.0],
            ]),
        )
    }

    /// A caller's solver built by `from_parts` has no surface generator: asking it for
    /// the fillet surface through the pub trait is the caller's input, not a defect.
    #[test]
    fn a_solver_without_a_generator_refuses_the_fillet_surface() {
        let k = Kernel::default();
        let (a, b) = surfaces();
        let mut s = solver(&a, &b);
        assert!(!s.has_surface_generator().unwrap());
        let line = |y: f64| {
            BSplineCurve::create_line_segment(3, Vec3::new(0.0, y, 0.0), Vec3::new(1.0, y, 0.0))
                .unwrap()
        };
        let (mut center, mut c1, mut c2) = (line(0.0), line(1.0), line(2.0));
        let (mut uv1, mut uv2) = (line(0.0), line(0.0));
        let e = s
            .create_fillet_surface(&k, &mut center, &mut c1, &mut c2, &[], &mut uv1, &mut uv2)
            .unwrap_err();
        assert_eq!(
            e,
            SolidError::blend_trace(
                "blend::fillet_intersector::create_fillet_surface",
                TraceFailure::SurfaceGeneratorMissing,
            )
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert!(!e.is_defect());
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR_NULL_POINTER));
    }

    #[test]
    fn construction_and_flags() {
        let k = &Kernel::default();
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0);
        let mut fi: FilletIntersector<'_, '_, NoSurfaceHandle, ()> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        assert!(!fi.base.base.do_boundary_point_on_curve_test);
        // the fillet flag keeps domains beyond the natural ones
        assert_eq!(fi.base.base.uv_domains[0], d);
        assert!(fi.is_kind_of(TYPE));
        assert!(!fi.is_kind_of(7));
        assert!(!fi.self_intersect());
        fi.set_self_intersect(true);
        assert!(fi.self_intersect());
        assert!(!fi.is_curr_fillet_touch_boundary());
        assert!(fi.curr_fillet_geom().is_none());
    }

    #[test]
    fn span_rejects_large_turn_and_keeps_offsets() {
        let k = &Kernel::default();
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut s = solver(&a, &b);
        let mut fi: FilletIntersector<'_, '_, NoSurfaceHandle, FilletGeomId> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        let p = fi
            .base
            .base
            .alloc_point(pnt([0.1, 0.0], [0.1, 0.0], [1.0, 0.0, 0.0], 0.0));
        let mut n = pnt([0.2, 0.0], [0.2, 0.0], [0.0, 1.0, 0.0], 0.1);
        n.point_type = IntersectionPointType::Singularity;
        let n = fi.base.base.alloc_point(n);
        let r = fi
            .test_span_accuracy(&mut s, &Kernel::default(), p, n, None)
            .unwrap();
        assert!(!r.found_good_point);
        assert!((r.angle_found_rad - core::f64::consts::FRAC_PI_2).abs() < 1e-12);
        assert_eq!(
            fi.base.base.point(n).unwrap().point_type,
            IntersectionPointType::Crossing
        );
        // a zero next tangent is SM_ERR: a typed blend failure with the status of the bare
        // `Upstream` it replaced (#13790)
        let z = fi
            .base
            .base
            .alloc_point(pnt([0.2, 0.0], [0.2, 0.0], [0.0, 0.0, 0.0], 0.1));
        let e = fi
            .test_span_accuracy(&mut s, &Kernel::default(), p, z, None)
            .unwrap_err();
        assert_eq!(
            e,
            SolidError::blend_trace(OP_SPAN, TraceFailure::SectionTangentZero { t: 0.1 })
        );
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(s.surface(0).unwrap().offset_distance(), 1.0);
    }

    #[test]
    fn span_accepts_straight_line_on_planes() {
        let k = &Kernel::default();
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut s = solver(&a, &b);
        let mut fi: FilletIntersector<'_, '_, NoSurfaceHandle, FilletGeomId> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        let p = fi
            .base
            .base
            .alloc_point(pnt([0.1, 0.0], [0.1, 0.0], [1.0, 0.0, 0.0], 0.0));
        let n = fi
            .base
            .base
            .alloc_point(pnt([0.2, 0.0], [0.2, 0.0], [1.0, 0.0, 0.0], 0.1));
        let m = fi
            .base
            .base
            .alloc_point(pnt([0.15, 0.0], [0.15, 0.0], [1.0, 0.0, 0.0], 0.05));
        let r = fi
            .test_span_accuracy(&mut s, &Kernel::default(), p, n, Some(m))
            .unwrap();
        assert!(r.found_good_point);
        assert!(r.deviation_found.is_none());
        // offsets restored
        assert_eq!(s.surface(0).unwrap().offset_distance(), 1.0);
        assert_eq!(s.surface(1).unwrap().offset_distance(), -2.0);
        assert_eq!(s.solver.saved_offsets, [1.0, -2.0]);
    }

    #[test]
    fn next_point_needs_a_crossing() {
        let k = &Kernel::default();
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut s = solver(&a, &b);
        let mut fi: FilletIntersector<'_, '_, NoSurfaceHandle, FilletGeomId> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        let mut t = pnt([0.1, 0.0], [0.1, 0.0], [1.0, 0.0, 0.0], 0.0);
        t.point_type = IntersectionPointType::TangentCurve;
        let p = fi.base.base.alloc_point(t);
        let n = fi.base.base.alloc_point(TsectPnt::new());
        let r = fi
            .compute_next_point(&mut s, &Kernel::default(), p, 0.1, n)
            .unwrap();
        assert!(!r.found_good_point && !r.clipped && !r.boundary_hit);
        // aliased non-crossing: no point, as upstream
        let r = fi
            .compute_next_point(&mut s, &Kernel::default(), p, 0.1, p)
            .unwrap();
        assert!(!r.found_good_point && !r.clipped && !r.boundary_hit);
        // a crossing reaches StepSolve, whose Newton solve (through the
        // SmConstantRadiusFS::LoadInitialValues override, blend.fillet_standard_solver_p2)
        // finds no point on these surfaces
        let c = fi
            .base
            .base
            .alloc_point(pnt([0.1, 0.0], [0.1, 0.0], [1.0, 0.0, 0.0], 0.0));
        let r = fi
            .compute_next_point(&mut s, &Kernel::default(), c, 0.1, n)
            .unwrap();
        assert!(
            !r.found_good_point && !r.clipped && !r.boundary_hit,
            "{r:?}"
        );
    }

    /// A solver whose `StepSolve` clips the step to `clip` (rescaling it, as
    /// upstream's i/o `rdStep`) and optionally fails after setting `rbClipped`.
    struct ClipSolver {
        clip: f64,
        fail: bool,
        /// `Some(l)`: the step is not clipped, keeps its size and lands `l` along the tangent.
        unclipped_landing: Option<f64>,
    }

    impl FilletSolverOps for ClipSolver {
        type FilletGeom = ();

        fn point_on_plane_solve(
            &mut self,
            _k: &Kernel,
            _plane_origin: Point3,
            _plane_normal: Vec3,
            _uv_domain1: &Extent2d,
            _uv_domain2: &Extent2d,
            _uv1: Point2,
            _uv2: Point2,
            _point: &mut TsectPnt,
        ) -> Result<bool> {
            Err(SolidError::sm_err("test"))
        }

        fn compute_point_values(
            &mut self,
            _k: &Kernel,
            uv_values: [Point2; 2],
            _uv_domain1: &Extent2d,
            _uv_domain2: &Extent2d,
            _curve_trace_direction: f64,
            point: &mut TsectPnt,
            _previous: Option<&TsectPnt>,
        ) -> Result<()> {
            point.point_type = IntersectionPointType::Crossing;
            *point.uv_pos_mut(SrfIndex::First) = uv_values[0];
            *point.uv_pos_mut(SrfIndex::Second) = uv_values[1];
            *point.uv_deriv_mut(SrfIndex::First) = Vec2::new(1.0, 0.0);
            *point.uv_deriv_mut(SrfIndex::Second) = Vec2::new(1.0, 0.0);
            *point.crv_pos_mut() = Vec3::new(uv_values[0].x, 0.0, 0.0);
            *point.crv_deriv_mut() = Vec3::new(1.0, 0.0, 0.0);
            Ok(())
        }

        fn step_solve(
            &mut self,
            _k: &Kernel,
            point: &TsectPnt,
            step_size: &mut f64,
            _uv_domain1: &Extent2d,
            _uv_domain2: &Extent2d,
            flags: &mut StepSolve,
            next: &mut TsectPnt,
        ) -> Result<()> {
            *flags = StepSolve::default();
            flags.clipped = self.unclipped_landing.is_none();
            if self.fail {
                return Err(SolidError::sm_err("test"));
            }
            if let Some(landing) = self.unclipped_landing {
                for s in SRFS {
                    *next.uv_pos_mut(s) = point.uv_pos(s) + point.uv_deriv(s) * landing;
                }
                flags.found_answer = true;
                return Ok(());
            }
            *step_size = self.clip;
            for s in SRFS {
                *next.uv_pos_mut(s) = point.uv_pos(s) + point.uv_deriv(s) * self.clip;
            }
            flags.found_answer = true;
            Ok(())
        }

        fn compute_surface_values(
            &mut self,
            _k: &Kernel,
            _uv_values: [Point2; 2],
            _point: &mut TsectPnt,
        ) -> Result<()> {
            Ok(())
        }

        fn compute_uv_vectors(&mut self, _k: &Kernel, _point: &mut TsectPnt) -> Result<()> {
            Ok(())
        }

        fn set_surfaces_to_zero_offset(&mut self) -> Result<()> {
            Ok(())
        }

        fn reload_surface_offsets(&mut self) -> Result<()> {
            Ok(())
        }

        fn offset_radii_can_change(&self) -> Result<bool> {
            Ok(false)
        }

        fn rail_surface_evaluate_1st_derivatives(
            &mut self,
            _k: &Kernel,
            _rail: usize,
            _uv: Point2,
        ) -> Result<(Point3, Vec3, Vec3)> {
            Ok((Vec3::ZERO, Vec3::ZERO, Vec3::ZERO))
        }

        fn set_status(&mut self, _status: FilStatus) -> Result<()> {
            Ok(())
        }

        fn last_fillet_geom(&self) -> Result<()> {
            Ok(())
        }

        fn self_intersection_handler(&self) -> Result<Option<HandlingAlgorithmType>> {
            Ok(None)
        }

        fn smooth_out_intersection(
            &mut self,
            _k: &Kernel,
            _pseudo: &mut FilletBrep,
            _geom: &(),
            _curves_3d: &mut Vec<BSplineCurve>,
            _uv_curves1: &mut Vec<BSplineCurve>,
            _uv_curves2: &mut Vec<BSplineCurve>,
        ) -> Result<()> {
            Ok(())
        }

        fn has_surface_generator(&self) -> Result<bool> {
            Ok(false)
        }

        fn create_fillet_surface(
            &mut self,
            _k: &Kernel,
            _center_line: &mut BSplineCurve,
            _curve1: &mut BSplineCurve,
            _curve2: &mut BSplineCurve,
            _points: &[TsectPnt],
            _uv1: &mut BSplineCurve,
            _uv2: &mut BSplineCurve,
        ) -> Result<(Option<Surface>, Option<LawCornerPieces>)> {
            Ok((None, None))
        }

        fn keep_law_corner_pieces(&mut self, _pieces: LawCornerPieces) -> Result<()> {
            Ok(())
        }

        fn skins_varying_balls(&self) -> Result<bool> {
            Ok(false)
        }

        fn set_fillet_surface(
            &mut self,
            _pseudo: &mut FilletBrep,
            _geom: &(),
            _surface: Option<Surface>,
        ) -> Result<()> {
            Ok(())
        }

        fn set_center_line_curve(
            &mut self,
            _pseudo: &mut FilletBrep,
            _geom: &(),
            _center_line: BSplineCurve,
        ) -> Result<()> {
            Ok(())
        }

        fn set_rail_curve(
            &mut self,
            _pseudo: &mut FilletBrep,
            _geom: &(),
            _rail: usize,
            _curve: BSplineCurve,
        ) -> Result<()> {
            Ok(())
        }

        fn set_rail_mate_uv_curve(
            &mut self,
            _pseudo: &mut FilletBrep,
            _geom: &(),
            _rail: usize,
            _uv_curve: BSplineCurve,
        ) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn next_point_uses_the_step_size_step_solve_returns() {
        let k = &Kernel::default();
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut fi: FilletIntersector<'_, '_, NoSurfaceHandle, ()> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        let p = fi
            .base
            .base
            .alloc_point(pnt([0.1, 0.0], [0.1, 0.0], [1.0, 0.0, 0.0], 0.0));
        let n = fi.base.base.alloc_point(TsectPnt::new());
        let mut s = ClipSolver {
            clip: 0.2,
            fail: false,
            unclipped_landing: None,
        };
        let r = fi
            .compute_next_point(&mut s, &Kernel::default(), p, 0.5, n)
            .unwrap();
        assert!(r.found_good_point && r.clipped && !r.boundary_hit);
        // rNextTSP.m_dCurveParameter = rTsectPnt.m_dCurveParameter + (clipped) dStepSize
        assert_eq!(fi.base.base.point(n).unwrap().curve_parameter, 0.2);

        // a failing StepSolve keeps the flags it set
        let mut s = ClipSolver {
            clip: 0.2,
            fail: true,
            unclipped_landing: None,
        };
        let r = fi
            .compute_next_point(&mut s, &Kernel::default(), p, 0.5, n)
            .unwrap();
        assert!(!r.found_good_point && r.clipped);
    }

    #[test]
    fn wr503_next_point_rejects_unclipped_short_step() {
        let k = &Kernel::default();
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut fi: FilletIntersector<'_, '_, NoSurfaceHandle, ()> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        let p = fi
            .base
            .base
            .alloc_point(pnt([0.1, 0.0], [0.1, 0.0], [1.0, 0.0, 0.0], 0.0));
        let n = fi.base.base.alloc_point(TsectPnt::new());

        // an unclipped step of 0.5 that lands a fifth of the step away is another root of the
        // equations, not the next point of this trace
        let mut s = ClipSolver {
            clip: 0.2,
            fail: false,
            unclipped_landing: Some(0.1),
        };
        let r = fi.compute_next_point(&mut s, k, p, 0.5, n).unwrap();
        assert!(!r.found_good_point && !r.clipped && !r.boundary_hit);

        // an unclipped step landing at nine tenths of the step is accepted
        let mut s = ClipSolver {
            clip: 0.2,
            fail: false,
            unclipped_landing: Some(0.45),
        };
        let r = fi.compute_next_point(&mut s, k, p, 0.5, n).unwrap();
        assert!(r.found_good_point && !r.clipped && !r.boundary_hit);
        assert_eq!(fi.base.base.point(n).unwrap().curve_parameter, 0.5);

        // a clipped step is accepted however short it is
        let mut s = ClipSolver {
            clip: 0.05,
            fail: false,
            unclipped_landing: None,
        };
        let r = fi.compute_next_point(&mut s, k, p, 0.5, n).unwrap();
        assert!(r.found_good_point && r.clipped);
        assert_eq!(fi.base.base.point(n).unwrap().curve_parameter, 0.05);
    }

    #[test]
    fn next_point_aliased_non_crossing_is_no_point() {
        let k = &Kernel::default();
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut fi: FilletIntersector<'_, '_, NoSurfaceHandle, ()> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        let mut q = pnt([0.1, 0.0], [0.1, 0.0], [1.0, 0.0, 0.0], 0.0);
        q.point_type = IntersectionPointType::TangentPoint;
        let p = fi.base.base.alloc_point(q);
        let mut s = ClipSolver {
            clip: 0.2,
            fail: false,
            unclipped_landing: None,
        };
        let r = fi
            .compute_next_point(&mut s, &Kernel::default(), p, 0.5, p)
            .unwrap();
        assert!(!r.found_good_point && !r.clipped && !r.boundary_hit);
        // an aliased crossing is still refused
        let c = fi
            .base
            .base
            .alloc_point(pnt([0.1, 0.0], [0.1, 0.0], [1.0, 0.0, 0.0], 0.0));
        assert!(fi
            .compute_next_point(&mut s, &Kernel::default(), c, 0.5, c)
            .is_err());
    }

    #[test]
    fn flush_curve_short_lists() {
        let k = &Kernel::default();
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut s = solver(&a, &b);
        let mut fi: FilletIntersector<'_, '_, NoSurfaceHandle, FilletGeomId> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        let mut out = TsectCurves::default();
        // no points: SM_ERR_NULL_POINTER
        assert!(fi
            .flush_curve(&mut s, &Kernel::default(), &mut FilletBrep::new(), &mut out)
            .is_err());
        // (not upstream, #16686) the same error exit through the noting wrapper notes the
        // geometry unmade, and nothing made
        assert_eq!(fi.take_flush_outcome(), FlushOutcome::default());
        assert!(fi
            .flush_curve_noting(&mut s, &Kernel::default(), &mut FilletBrep::new(), &mut out)
            .is_err());
        assert_eq!(
            fi.take_flush_outcome(),
            FlushOutcome {
                unmade: true,
                made: false
            }
        );
        // one point on the boundary of the first domain
        let p = fi
            .base
            .base
            .alloc_point(pnt([1.0, 0.5], [0.5, 0.5], [1.0, 0.0, 0.0], 0.0));
        fi.base.base.add_point_to_curve(p).unwrap();
        fi.flush_curve(&mut s, &Kernel::default(), &mut FilletBrep::new(), &mut out)
            .unwrap();
        assert!(fi.curr_fillet_touch_boundary());
        assert!(fi.base.base.curve_points().is_empty());
        assert!(out.curve_types.is_empty());
        // two points evaluate the offset rails, then reach the solver's
        // self-intersection handler, which is the missing executive's member
        // (a NULL dereference upstream)
        let p = fi
            .base
            .base
            .alloc_point(pnt([0.1, 0.5], [0.5, 0.5], [1.0, 0.0, 0.0], 0.0));
        let q = fi
            .base
            .base
            .alloc_point(pnt([0.2, 0.5], [0.5, 0.5], [1.0, 0.0, 0.0], 0.1));
        fi.base.base.add_point_to_curve(p).unwrap();
        fi.base.base.add_point_to_curve(q).unwrap();
        let e = fi
            .flush_curve(&mut s, &Kernel::default(), &mut FilletBrep::new(), &mut out)
            .unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }), "{e:?}");
        assert!(!fi.curr_fillet_touch_boundary());
    }

    #[test]
    fn base_members_delegate_to_the_solver_base() {
        use crate::blend::fillet_solver::p1::FilletExecutiveRef;
        let (a, b) = surfaces();
        let mut s = solver(&a, &b);
        let k = Kernel::default();

        s.set_status(FilStatus::SurfSkinningFailure).unwrap();
        assert_eq!(s.solver.status(), FilStatus::SurfSkinningFailure);
        s.set_status(FilStatus::Processed).unwrap();
        assert_eq!(s.solver.status(), FilStatus::Processed);

        assert!(!s.has_surface_generator().unwrap());
        // the base constructor's geometry lives in the pseudo B-rep
        assert!(matches!(
            s.last_fillet_geom().unwrap_err(),
            SolidError::InvalidInput { .. }
        ));
        let mut pseudo = FilletBrep::new();
        let g = s
            .solver
            .add_constructor_fillet_geom(
                &k,
                &mut pseudo,
                crate::blend::fillet_geom::p1::FilletSolverId(0),
            )
            .unwrap();
        assert_eq!(s.last_fillet_geom().unwrap(), g);
        // its offset surfaces are copies of the solver's (set before the geometry here)
        assert!(pseudo
            .geom(g)
            .unwrap()
            .off_surfs
            .iter()
            .all(Option::is_some));

        // FlushCurve's writes go to the geometry in the pseudo B-rep
        let mut curves = Vec::new();
        flush_crv(
            3,
            &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(2.0, 0.0, 0.0),
                Point3::new(3.0, 0.0, 0.0),
            ],
            &[0.0, 1.0],
            &mut curves,
        )
        .unwrap();
        let line = curves.pop().unwrap();
        s.set_center_line_curve(&mut pseudo, &g, line.clone())
            .unwrap();
        assert!(pseudo.geom(g).unwrap().center_line_curve().is_some());
        s.set_fillet_surface(&mut pseudo, &g, None).unwrap();
        assert!(pseudo
            .geom(g)
            .unwrap()
            .fillet_surface(None)
            .unwrap()
            .is_none());
        // a geometry without rails: upstream dereferences NULL
        assert!(matches!(
            s.set_rail_curve(&mut pseudo, &g, 0, line.clone())
                .unwrap_err(),
            SolidError::InvalidInput { .. }
        ));
        assert!(matches!(
            s.set_rail_mate_uv_curve(&mut pseudo, &g, 1, line)
                .unwrap_err(),
            SolidError::InvalidInput { .. }
        ));

        // the handler is the executive's member
        assert!(matches!(
            s.self_intersection_handler().unwrap_err(),
            SolidError::InvalidInput { .. }
        ));
        s.solver.set_fillet_executive(Some(FilletExecutiveRef));
        assert_eq!(s.self_intersection_handler().unwrap(), None);
        s.solver.executive_self_intersection_handler =
            Some(crate::blend::fillet_solver::p1::MakeSurfaceBlendSih::new(1.0).algorithm_type());
        assert_eq!(
            s.self_intersection_handler().unwrap(),
            Some(HandlingAlgorithmType::Blending)
        );

        // ComputeSurfaceValues runs the SmConstantRadiusFS::SetupOffsetValues override
        // (blend.fillet_standard_solver_p1): radius times orientation on both rails
        s.solver.surfaces[1]
            .as_mut()
            .unwrap()
            .surface
            .set_offset_distance(0.0);
        let mut p = TsectPnt::new();
        s.compute_surface_values(&k, [Point2::new(0.5, 0.5); 2], &mut p)
            .expect("ported constant-radius surface values");
        assert_eq!(s.surface(0).unwrap().offset_distance(), 1.0);
        assert_eq!(s.surface(1).unwrap().offset_distance(), -2.0);
        assert_eq!(p.srf_pos(SrfIndex::First), Vec3::new(0.5, 0.5, 1.0));
        assert_eq!(p.srf_pos(SrfIndex::Second), Vec3::new(0.5, -2.0, 0.5));
        assert_eq!(p.srf_norm(SrfIndex::First), Vec3::new(0.0, 0.0, 1.0));
        assert_eq!(p.srf_norm(SrfIndex::Second), Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(p.crv_pos(), p.srf_pos(SrfIndex::First));
        assert_eq!(
            crate::blend::fillet_solver::p1::FilletSolverOps::solver_type(&s).unwrap(),
            crate::blend::fillet_solver::p1::FilletSolverType::ConstRadiusAssisted
        );

        // StepSolve is the base's (unit blend.fillet_solver_p3) dispatched on this
        // solver: a clipped step finds no boundary point here and goes on to the Newton
        // solve (through the SmConstantRadiusFS::LoadInitialValues override,
        // blend.fillet_standard_solver_p2), which finds no point; the clip it recorded
        // first is kept
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let cur = pnt([0.9, 0.5], [0.9, 0.5], [1.0, 0.0, 0.0], 0.0);
        let mut step = 0.5;
        let mut flags = StepSolve::default();
        let mut next = TsectPnt::new();
        s.step_solve(&k, &cur, &mut step, &d, &d, &mut flags, &mut next)
            .unwrap();
        assert!(
            flags.clipped && !flags.found_answer && !flags.boundary_hit,
            "{flags:?}"
        );
    }

    #[test]
    fn mid_point_and_flush_crv() {
        let a = pnt([0.0, 0.0], [1.0, 1.0], [2.0, 0.0, 0.0], 0.0);
        let mut b = pnt([1.0, 2.0], [3.0, 1.0], [0.0, 4.0, 0.0], 1.0);
        b.deviation = 0.25;
        let mut m = TsectPnt::new();
        find_guess_mid_tsect_pnt(&a, &b, 0.25, &mut m);
        assert_eq!(m.curve_parameter, 0.25);
        assert_eq!(m.deviation, 0.25);
        assert!((m.crv_deriv().length() - 2.5).abs() < 1e-12);
        let mut z = TsectPnt::new();
        let a0 = pnt([0.0, 0.0], [1.0, 1.0], [0.0, 0.0, 0.0], 0.0);
        find_guess_mid_tsect_pnt(&a0, &a0, 0.5, &mut z);
        assert_eq!(z.crv_deriv(), Vec3::new(0.0, 0.0, 0.0));

        let mut out = Vec::new();
        flush_crv(3, &[], &[], &mut out).unwrap();
        assert!(out.is_empty());
        let poly: Vec<Point3> = (0..7).map(|i| Vec3::new(f64::from(i), 0.0, 0.0)).collect();
        flush_crv(3, &poly, &[0.0, 1.0, 2.0], &mut out).unwrap();
        assert_eq!(out.len(), 1);
        assert!(flush_crv(3, &poly, &[0.0, 1.0], &mut out).is_err());
    }

    /// A solver for the skin check (#15256): balls centred on the x axis at `x = t`, radius
    /// `r0 + rate t`, with rails at `(t, 0, r)` and `(t, r, 0)`; both surfaces' parameters
    /// are `(t, v)`. Its plane solve fails with an error `err_first` times, finds no
    /// section `fail_first` times (counting those), then
    /// the one on the plane, and records each solve's start; `skin` is the round's surface
    /// it builds.
    struct SkinMock {
        r0: f64,
        rate: f64,
        fail_first: usize,
        err_first: usize,
        calls: usize,
        starts: Vec<[Point2; 2]>,
        skin: Option<Surface>,
        drop_curves: bool,
    }

    impl SkinMock {
        fn new(r0: f64, rate: f64, skin: Option<Surface>) -> Self {
            Self {
                r0,
                rate,
                fail_first: 0,
                err_first: 0,
                calls: 0,
                starts: Vec::new(),
                skin,
                drop_curves: false,
            }
        }
    }

    impl FilletSolverOps for SkinMock {
        type FilletGeom = ();

        fn point_on_plane_solve(
            &mut self,
            _k: &Kernel,
            plane_origin: Point3,
            _plane_normal: Vec3,
            _uv_domain1: &Extent2d,
            _uv_domain2: &Extent2d,
            uv1: Point2,
            uv2: Point2,
            point: &mut TsectPnt,
        ) -> Result<bool> {
            self.calls += 1;
            self.starts.push([uv1, uv2]);
            if self.calls <= self.err_first {
                return Err(SolidError::sm_err("test"));
            }
            if self.calls <= self.fail_first {
                return Ok(false);
            }
            *point.uv_pos_mut(SrfIndex::First) = Point2::new(plane_origin.x, 0.5);
            *point.uv_pos_mut(SrfIndex::Second) = Point2::new(plane_origin.x, 0.5);
            Ok(true)
        }

        fn compute_point_values(
            &mut self,
            _k: &Kernel,
            uv_values: [Point2; 2],
            _uv_domain1: &Extent2d,
            _uv_domain2: &Extent2d,
            _curve_trace_direction: f64,
            point: &mut TsectPnt,
            _previous: Option<&TsectPnt>,
        ) -> Result<()> {
            point.point_type = IntersectionPointType::Crossing;
            *point.uv_pos_mut(SrfIndex::First) = uv_values[0];
            *point.uv_pos_mut(SrfIndex::Second) = uv_values[1];
            *point.uv_deriv_mut(SrfIndex::First) = Vec2::new(1.0, 0.0);
            *point.uv_deriv_mut(SrfIndex::Second) = Vec2::new(1.0, 0.0);
            *point.crv_pos_mut() = Vec3::new(uv_values[0].x, 0.0, 0.0);
            *point.crv_deriv_mut() = Vec3::new(1.0, 0.0, 0.0);
            Ok(())
        }

        fn step_solve(
            &mut self,
            _k: &Kernel,
            _point: &TsectPnt,
            _step_size: &mut f64,
            _uv_domain1: &Extent2d,
            _uv_domain2: &Extent2d,
            _flags: &mut StepSolve,
            _next: &mut TsectPnt,
        ) -> Result<()> {
            Err(SolidError::sm_err("test"))
        }

        fn compute_surface_values(
            &mut self,
            _k: &Kernel,
            _uv_values: [Point2; 2],
            _point: &mut TsectPnt,
        ) -> Result<()> {
            Ok(())
        }

        fn compute_uv_vectors(&mut self, _k: &Kernel, _point: &mut TsectPnt) -> Result<()> {
            Ok(())
        }

        fn set_surfaces_to_zero_offset(&mut self) -> Result<()> {
            Ok(())
        }

        fn reload_surface_offsets(&mut self) -> Result<()> {
            Ok(())
        }

        fn offset_radii_can_change(&self) -> Result<bool> {
            Ok(true)
        }

        fn rail_surface_evaluate_1st_derivatives(
            &mut self,
            _k: &Kernel,
            rail: usize,
            uv: Point2,
        ) -> Result<(Point3, Vec3, Vec3)> {
            let t = uv.x;
            let r = self.r0 + self.rate * t;
            Ok(if rail == 0 {
                (
                    Vec3::new(t, 0.0, r),
                    Vec3::new(1.0, 0.0, self.rate),
                    Vec3::ZERO,
                )
            } else {
                (
                    Vec3::new(t, r, 0.0),
                    Vec3::new(1.0, self.rate, 0.0),
                    Vec3::ZERO,
                )
            })
        }

        fn set_status(&mut self, _status: FilStatus) -> Result<()> {
            Ok(())
        }

        fn last_fillet_geom(&self) -> Result<()> {
            Ok(())
        }

        fn self_intersection_handler(&self) -> Result<Option<HandlingAlgorithmType>> {
            Ok(self.drop_curves.then_some(HandlingAlgorithmType::Smoothing))
        }

        fn smooth_out_intersection(
            &mut self,
            _k: &Kernel,
            _pseudo: &mut FilletBrep,
            _geom: &(),
            curves_3d: &mut Vec<BSplineCurve>,
            _uv_curves1: &mut Vec<BSplineCurve>,
            _uv_curves2: &mut Vec<BSplineCurve>,
        ) -> Result<()> {
            // a caller's smoothing that breaks the contract: it keeps only the centre line
            if self.drop_curves {
                curves_3d.truncate(1);
            }
            Ok(())
        }

        fn has_surface_generator(&self) -> Result<bool> {
            Ok(true)
        }

        fn create_fillet_surface(
            &mut self,
            _k: &Kernel,
            _center_line: &mut BSplineCurve,
            _curve1: &mut BSplineCurve,
            _curve2: &mut BSplineCurve,
            _points: &[TsectPnt],
            _uv1: &mut BSplineCurve,
            _uv2: &mut BSplineCurve,
        ) -> Result<(Option<Surface>, Option<LawCornerPieces>)> {
            Ok((self.skin.clone(), None))
        }

        fn keep_law_corner_pieces(&mut self, _pieces: LawCornerPieces) -> Result<()> {
            Ok(())
        }

        fn skins_varying_balls(&self) -> Result<bool> {
            Ok(true)
        }

        fn set_fillet_surface(
            &mut self,
            _pseudo: &mut FilletBrep,
            _geom: &(),
            _surface: Option<Surface>,
        ) -> Result<()> {
            Ok(())
        }

        fn set_center_line_curve(
            &mut self,
            _pseudo: &mut FilletBrep,
            _geom: &(),
            _center_line: BSplineCurve,
        ) -> Result<()> {
            Ok(())
        }

        fn set_rail_curve(
            &mut self,
            _pseudo: &mut FilletBrep,
            _geom: &(),
            _rail: usize,
            _curve: BSplineCurve,
        ) -> Result<()> {
            Ok(())
        }

        fn set_rail_mate_uv_curve(
            &mut self,
            _pseudo: &mut FilletBrep,
            _geom: &(),
            _rail: usize,
            _uv_curve: BSplineCurve,
        ) -> Result<()> {
            Ok(())
        }
    }

    /// The flat chord between the rails of radius `r0` balls on the x axis, from `x = x0` to
    /// `x0 + 1` over the parameter `u` in [0, 1]: `r0 (1 - 1/sqrt 2)` off the balls in its
    /// middle.
    fn chord_skin(r0: f64, x0: f64) -> Surface {
        bilinear([
            [x0, 0.0, r0],
            [x0 + 1.0, 0.0, r0],
            [x0, r0, 0.0],
            [x0 + 1.0, r0, 0.0],
        ])
    }

    /// Stations at the parameters `ts` on the mock's balls.
    fn skin_stations(ts: &[f64]) -> Vec<TsectPnt> {
        ts.iter()
            .map(|&t| pnt([t, 0.5], [t, 0.5], [1.0, 0.0, 0.0], t))
            .collect()
    }

    fn skin_check(mock: &mut SkinMock, ts: &[f64], skin: &Surface) -> Result<SkinCheck> {
        let k = &Kernel::default();
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let fi: FilletIntersector<'_, '_, NoSurfaceHandle, ()> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        skin_splits_fresh(&fi, mock, k, &skin_stations(ts), &[skin])
    }

    /// `FlushCurve` over three stations on the mock's balls, whose skin is the mock's.
    fn flush_with(mock: SkinMock) -> Result<()> {
        flush_over(mock, &[0.0, 0.5, 1.0])
    }

    /// `FlushCurve` over stations at `ts` on the mock's balls, whose skin is the mock's.
    fn flush_over(mut mock: SkinMock, ts: &[f64]) -> Result<()> {
        flush_over_with(&mut mock, ts)
    }

    /// [`flush_over`] with the caller's mock, whose record it keeps.
    fn flush_over_with(mock: &mut SkinMock, ts: &[f64]) -> Result<()> {
        let k = &Kernel::default();
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut fi: FilletIntersector<'_, '_, NoSurfaceHandle, ()> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        for p in skin_stations(ts) {
            let id = fi.base.base.alloc_point(p);
            fi.base.base.add_point_to_curve(id).unwrap();
        }
        let mut out = TsectCurves::default();
        fi.flush_curve(mock, k, &mut FilletBrep::new(), &mut out)
    }

    /// A caller's solver whose smoothing hands back fewer curves than it took is the
    /// caller's input, not a kernel defect.
    #[test]
    fn smoothing_that_drops_curves_is_the_callers_input() {
        let mut mock = SkinMock::new(1.0, 0.0, Some(chord_skin(1.0, 0.0)));
        mock.drop_curves = true;
        let e = flush_with(mock).unwrap_err();
        assert_eq!(
            e,
            SolidError::blend_trace(OP_FLUSH, TraceFailure::SmoothedCurveMissing)
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert!(!e.is_defect());
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR_NULL_POINTER));
    }

    #[test]
    fn the_skin_check_measures_the_worst_distance_and_splits_where_it_is_past() {
        let skin = chord_skin(1.0, 0.0);
        let mut mock = SkinMock::new(1.0, 0.0, None);
        let SkinCheck {
            splits,
            worst,
            not_finite_at,
        } = skin_check(&mut mock, &[0.0, 1.0], &skin).unwrap();
        assert_eq!((splits.len(), not_finite_at), (1, None));
        let (j, at, _) = &splits[0];
        assert_eq!(*j, 0);
        assert!((at - 0.5).abs() < 1e-9, "{at}");
        assert!(
            (worst - (1.0 - core::f64::consts::FRAC_1_SQRT_2)).abs() < 1e-9,
            "{worst}"
        );
    }

    /// Before, a section that did not project into its span refused the round ("a span's
    /// middle section is not on its skin"); now the span takes that section at its middle
    /// knot, unmeasured, as the span equalisation places a station.
    #[test]
    fn a_section_off_its_skin_splits_the_span_at_its_knot() {
        let skin = chord_skin(1.0, 5.0);
        let mut mock = SkinMock::new(1.0, 0.0, None);
        let SkinCheck { splits, worst, .. } = skin_check(&mut mock, &[0.0, 1.0], &skin).unwrap();
        assert_eq!(splits.len(), 1);
        let (j, at, mid) = &splits[0];
        assert_eq!((*j, *at), (0, 0.5));
        assert_eq!(mid.curve_parameter, 0.5);
        assert!(worst.is_infinite());
    }

    #[test]
    fn balls_whose_radius_outruns_their_centres_are_refused_as_nesting() {
        let skin = chord_skin(1.0, 0.0);
        let mut mock = SkinMock::new(1.0, 2.0, None);
        let e = skin_check(&mut mock, &[0.0, 1.0], &skin).unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::BallsNest {
                s: 0.5,
                rate: 2.0,
                speed: 1.0
            }),
            "{e:?}"
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::BallsFold);
        assert!(e.is_refusal());
    }

    /// A value that is not finite proves nothing about the skin: the span is split at its
    /// knot (as before, when a NaN distance split the span), and the round is refused as a
    /// defect only if it stays not finite to the cap.
    #[test]
    fn a_skin_measure_that_is_not_finite_splits_and_is_a_defect_at_the_cap() {
        let skin = chord_skin(1.0, 0.0);
        let mut mock = SkinMock::new(f64::NAN, 0.0, None);
        let SkinCheck {
            splits,
            not_finite_at,
            ..
        } = skin_check(&mut mock, &[0.0, 1.0], &skin).unwrap();
        assert_eq!(not_finite_at, Some(0.5));
        assert_eq!((splits.len(), splits[0].1), (1, 0.5));
        let e = flush_with(SkinMock::new(f64::NAN, 0.0, Some(skin))).unwrap_err();
        assert!(
            matches!(
                e.blend_failure(),
                Some(BlendFailure::SkinMeasureNotFinite { .. })
            ),
            "{e:?}"
        );
        assert!(e.is_defect());
    }

    #[test]
    fn a_skin_that_does_not_run_over_its_stations_is_a_port_invariant() {
        let skin = chord_skin(1.0, 0.0);
        let mut mock = SkinMock::new(1.0, 0.0, None);
        let e = skin_check(&mut mock, &[0.0, 2.0], &skin).unwrap_err();
        assert!(
            matches!(
                e,
                SolidError::PortInvariant {
                    reason: "the skin does not run over its stations' parameters",
                    ..
                }
            ),
            "{e:?}"
        );
    }

    #[test]
    fn a_middle_section_is_solved_once_from_the_interpolated_guess_then_refused_as_not_converging()
    {
        let skin = chord_skin(1.0, 0.0);
        // the stations' feet are at (0, 1/2) and (1, 1/2) on both faces: the one solve
        // starts from their midpoint, never from a station
        let guess = [Point2::new(0.5, 0.5), Point2::new(0.5, 0.5)];
        // found from the guess: the check goes on
        let mut mock = SkinMock::new(1.0, 0.0, None);
        let c = skin_check(&mut mock, &[0.0, 1.0], &skin).unwrap();
        assert_eq!((mock.calls, c.splits.len()), (1, 1));
        assert_eq!(mock.starts, vec![guess]);
        // not found from the guess (a later start would find it): refused, not retried
        let mut mock = SkinMock::new(1.0, 0.0, None);
        mock.fail_first = 1;
        let e = skin_check(&mut mock, &[0.0, 1.0], &skin).unwrap_err();
        assert_eq!(mock.starts, vec![guess]);
        match e.blend_failure() {
            Some(&BlendFailure::StationDidNotConverge {
                s,
                residual,
                step,
                iterations,
                ..
            }) => {
                // (the plane solve reports only whether it found the section)
                assert_eq!((s, residual, step, iterations), (0.5, None, None, None));
            }
            other => panic!("{other:?}"),
        }
        assert!(e.is_defect());
        assert!(e.cause().is_none(), "{e:?}");
        // a solve that fails with an error: refused, not retried, with that error as cause
        let mut mock = SkinMock::new(1.0, 0.0, None);
        mock.err_first = 1;
        let e = skin_check(&mut mock, &[0.0, 1.0], &skin).unwrap_err();
        assert_eq!(mock.starts, vec![guess]);
        assert!(
            matches!(
                e.blend_failure(),
                Some(&BlendFailure::StationDidNotConverge { s, .. }) if s == 0.5
            ),
            "{e:?}"
        );
        assert!(e.is_defect());
        assert!(e.cause().is_some(), "{e:?}");
    }

    /// The station cap is checked after the span equalisation, not only before it: one
    /// split at the small end of stations graded by 2.5 (within the equaliser's 2.8) passes
    /// the check before (7 stations and 1 split, against a cap of 8), and the equalisation
    /// then cascades along the grading to 13 stations. Past the cap they are refused, so no
    /// skin is built on them; at a cap of 13 they are kept.
    #[test]
    fn stations_the_span_equalisation_takes_past_the_cap_are_refused() {
        let mut ts = vec![0.0];
        let mut span = 1.0;
        for _ in 0..6 {
            ts.push(ts.last().unwrap() + span);
            span *= 2.5;
        }
        let end = *ts.last().unwrap();
        let ts: Vec<f64> = ts.iter().map(|t| t / end).collect();
        let k = &Kernel::default();
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let fi: FilletIntersector<'_, '_, NoSurfaceHandle, ()> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        let add = |cap: usize| {
            let mut mock = SkinMock::new(1.0, 0.0, None);
            let mid = 0.5 * ts[1];
            let split = (0, mid, skin_stations(&[mid]).remove(0));
            fi.add_skin_stations(
                &mut mock,
                k,
                skin_stations(&ts),
                ts.clone(),
                vec![split],
                cap,
            )
            .unwrap()
        };
        // (the stations are already equalised: the cascade is the split's)
        assert_eq!(ts.len() + 1, 8);
        assert!(add(8).is_none());
        assert!(add(12).is_none());
        let (pnts, knots) = add(13).unwrap();
        assert_eq!((pnts.len(), knots.len()), (13, 13));
    }

    /// A skin that stays off its balls whatever the stations (the mock builds the same flat
    /// chord every round) reaches the cap and is refused with the numbers. Its worst
    /// distance is the same every round, but finite: the check goes on to the cap, as a
    /// variable round whose worst distance stalls for a round and then drops is kept
    /// (#27335).
    #[test]
    fn a_skin_still_off_its_balls_at_the_cap_is_refused_with_its_numbers() {
        let e = flush_with(SkinMock::new(1.0, 0.0, Some(chord_skin(1.0, 0.0)))).unwrap_err();
        let tol = {
            let k = &Kernel::default();
            let (a, b) = surfaces();
            let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
            let fi: FilletIntersector<'_, '_, NoSurfaceHandle, ()> =
                FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
            fi.base.base.this_approx_tol_3d
        };
        match e.blend_failure() {
            Some(&BlendFailure::SkinPastStationCap {
                asked,
                reached,
                stations,
                rounds,
            }) => {
                assert_eq!(asked, tol);
                assert!(
                    (reached - (1.0 - core::f64::consts::FRAC_1_SQRT_2)).abs() < 1e-9,
                    "{reached}"
                );
                assert_eq!(rounds, SKIN_ROUNDS, "{e}");
                assert!(stations > 3, "{e}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(e.kind(), crate::error::ErrorKind::NotWithinTolerance);
    }

    /// A skin whose spans' sections stay off it (the mock's chord runs 5 past the balls, as
    /// in `a_section_off_its_skin_splits_the_span_at_its_knot`) measures no span in round 0
    /// nor in round 1: its worst distance is infinite twice, so it is refused after round 1
    /// with the numbers, not after `SKIN_ROUNDS` rounds of stations (#27335).
    #[test]
    fn a_skin_whose_sections_stay_off_it_is_refused_after_round_1() {
        let e = flush_with(SkinMock::new(1.0, 0.0, Some(chord_skin(1.0, 5.0)))).unwrap_err();
        match e.blend_failure() {
            Some(&BlendFailure::SkinPastStationCap {
                asked,
                reached,
                rounds,
                ..
            }) => {
                assert_eq!(asked, mock_tol());
                assert!(reached.is_infinite(), "{reached}");
                assert_eq!(rounds, 1, "{e}");
            }
            other => panic!("{other:?}"),
        }
    }

    /// The tolerance of the mock's intersector.
    fn mock_tol() -> f64 {
        let k = &Kernel::default();
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let fi: FilletIntersector<'_, '_, NoSurfaceHandle, ()> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        fi.base.base.this_approx_tol_3d
    }

    /// A skin on its balls at both stations and at the span's middle, where the samples
    /// measure it, but bulged twenty times the tolerance off them in between (closed form,
    /// `skin_bound::tests::bulged_tube`): the samples alone kept it (no split, the largest
    /// distance measured 0); the proved bound over the whole span splits it, and its bound
    /// covers the bulge's peak.
    #[test]
    fn a_skin_off_its_balls_between_the_samples_is_split_on_its_bound() {
        let tol = mock_tol();
        let peak = 20.0 * tol;
        let bump = peak * 12.0 * 3.0_f64.sqrt();
        let skin = skin_bound::tests::bulged_tube(1.0, bump);
        let mut mock = SkinMock::new(1.0, 0.0, None);
        let SkinCheck {
            splits,
            worst,
            not_finite_at,
        } = skin_check(&mut mock, &[0.0, 1.0], &skin).unwrap();
        assert_eq!((splits.len(), not_finite_at), (1, None), "{worst}");
        let (j, at, _) = &splits[0];
        assert_eq!(*j, 0);
        assert!((at - 0.5).abs() < 1e-9, "{at}");
        assert!(worst >= peak, "{worst} < {peak}");
        // the samples on the middle iso-curve see the skin on its balls
        let k = &Kernel::default();
        let cone = EnvelopeCone {
            c: Point3::new(0.5, 0.0, 0.0),
            r: 1.0,
            axis: None,
        };
        for share in SKIN_SHARES {
            let off = cone.distance(skin.evaluate_point(k, Point2::new(0.5, share)).unwrap());
            assert!(off.abs() < 1e-12, "{share}: {off}");
        }
    }

    /// The same skin on its balls everywhere is kept: its proved bound is rounding only.
    #[test]
    fn a_skin_on_its_balls_is_kept_on_its_bound() {
        let skin = skin_bound::tests::bulged_tube(1.0, 0.0);
        let mut mock = SkinMock::new(1.0, 0.0, None);
        let c = skin_check(&mut mock, &[0.0, 1.0], &skin).unwrap();
        assert!(c.splits.is_empty(), "{:?}", c.worst);
        assert!(c.worst < 1e-12, "{}", c.worst);
    }

    /// Through `FlushCurve`: the bulged skin (the mock builds it whatever the stations) is
    /// refused at the cap; with the samples alone the round was kept after one round, off
    /// its balls by twenty times the tolerance.
    #[test]
    fn a_skin_off_its_balls_between_the_samples_is_refused_at_the_cap() {
        let tol = mock_tol();
        let bump = 20.0 * tol * 12.0 * 3.0_f64.sqrt();
        let skin = skin_bound::tests::bulged_tube(1.0, bump);
        let e = flush_over(SkinMock::new(1.0, 0.0, Some(skin)), &[0.0, 1.0]).unwrap_err();
        match e.blend_failure() {
            Some(&BlendFailure::SkinPastStationCap { asked, reached, .. }) => {
                assert_eq!(asked, tol);
                assert!(reached > tol, "{reached}");
            }
            other => panic!("{other:?}"),
        }
    }

    /// [`FilletIntersector::skin_splits`] of one round, with no sections kept from before.
    fn skin_splits_fresh(
        fi: &FilletIntersector<'_, '_, NoSurfaceHandle, ()>,
        mock: &mut SkinMock,
        k: &Kernel,
        pnts: &[TsectPnt],
        skins: &[&Surface],
    ) -> Result<SkinCheck> {
        fi.skin_splits(
            mock,
            k,
            pnts,
            skins,
            &mut MidSections::new(),
            &mut SpanProofs::new(),
        )
    }

    /// A span whose skin was kept is not solved again in the next round (#15482): its
    /// middle section depends only on its two stations, which stay, so it is kept with them.
    /// The mock's tube of radius 1 is off its balls (radius `1 + 2 tol t`) by `2 tol t`: the
    /// spans near `t = 0` are kept every round and those past the middle split every round,
    /// to the cap. Each solve starts from its span's stations' middle (the mock records it):
    /// a span the check or the equaliser splits is gone, so a start seen twice is a kept
    /// span solved again.
    #[test]
    fn a_kept_span_is_not_solved_again_in_the_next_skin_round() {
        let tol = mock_tol();
        let skin = skin_bound::tests::bulged_tube(1.0, 0.0);
        let mut mock = SkinMock::new(1.0, 2.0 * tol, Some(skin));
        let e = flush_over_with(&mut mock, &[0.0, 0.25, 0.5, 0.75, 1.0]).unwrap_err();
        match e.blend_failure() {
            Some(&BlendFailure::SkinPastStationCap { rounds, .. }) => {
                assert!(rounds >= 2, "{e}");
            }
            other => panic!("{other:?}"),
        }
        assert!(
            mock.starts.iter().any(|[a, _]| a.x < 0.25),
            "a span near the start is solved: {:?}",
            mock.starts
        );
        let mut seen = std::collections::BTreeSet::new();
        let again: Vec<[Point2; 2]> = mock
            .starts
            .iter()
            .copied()
            .filter(|[a, b]| {
                !seen.insert([a.x.to_bits(), a.y.to_bits(), b.x.to_bits(), b.y.to_bits()])
            })
            .collect();
        assert!(again.is_empty(), "kept spans solved again: {again:?}");
    }

    /// A cancellation reaches the skin check's rounds.
    #[test]
    fn the_skin_check_polls_cancellation() {
        let skin = chord_skin(1.0, 0.0);
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        let mut k = Kernel::default();
        k.set_cancel_token(token);
        let k = &k;
        let (a, b) = surfaces();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let fi: FilletIntersector<'_, '_, NoSurfaceHandle, ()> =
            FilletIntersector::new(k, &a, &d, &b, &d, None).unwrap();
        let mut mock = SkinMock::new(1.0, 0.0, None);
        let e = skin_splits_fresh(&fi, &mut mock, k, &skin_stations(&[0.0, 1.0]), &[&skin])
            .unwrap_err();
        assert!(matches!(e, SolidError::Cancelled { .. }), "{e:?}");
    }

    /// A skin of a kind the generator does not build is a port invariant, not a pass.
    #[test]
    fn a_skin_neither_b_spline_nor_definition_is_a_port_invariant() {
        let plane = Surface::from(crate::surface::plane::Plane::new(
            Point3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        let mut mock = SkinMock::new(1.0, 0.0, None);
        let e = skin_check(&mut mock, &[0.0, 1.0], &plane).unwrap_err();
        assert!(matches!(e, SolidError::PortInvariant { .. }), "{e:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
