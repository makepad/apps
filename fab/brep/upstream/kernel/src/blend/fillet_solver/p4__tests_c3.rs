
    use super::*;
    use crate::blend::fillet_custom_solver::{ConstantRadiusAssistedFs, SurfaceId};
    use crate::curve::ellipse::{Ellipse, EllipseOptions};
    use crate::curve::line::Line;
    use crate::intersect::surface_intersector::p1::IntersectionPointType;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::surface::offset_surface;

    fn bilinear(p: [[f64; 3]; 4]) -> Surface {
        let [a, b, c, d] = p.map(Vec3::from);
        Surface::from(BSplineSurface::create_bilinear_surface(a, b, c, d).unwrap())
    }

    /// The plane z = 0 and the plane x = 0 over the unit square.
    fn planes() -> (Surface, Surface) {
        (
            bilinear([
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
            ]),
            bilinear([
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, 1.0, 1.0],
            ]),
        )
    }

    /// The planes of [`planes`] as `SmPlane`s (`sm_TestAnalyticSurface` accepts a
    /// plane without the planarity test).
    fn analytic_planes() -> (Surface, Surface) {
        use crate::geom::vector2d::Vec2;
        use crate::surface::plane::Plane;
        let domain = planes().0.natural_uv_domain_if_built();
        let plane = |x: [f64; 3], y: [f64; 3]| {
            Surface::from(Plane::new(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::from(x),
                Vec3::from(y),
                Vec2::new(1.0, 1.0),
                &domain,
            ))
        };
        (
            plane([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            plane([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        )
    }

    fn offset(k: &Kernel, d: f64, base: &Surface) -> Surface {
        Surface::from(offset_surface::OffsetSurface::new(k, d, base.clone(), false, 0).unwrap())
    }

    fn solver(k: &Kernel, a: &Surface, b: &Surface) -> ConstantRadiusAssistedFs {
        ConstantRadiusAssistedFs::from_parts(
            0.001,
            0.5,
            0.03,
            [0.25, 0.25],
            [
                Some(OffsetSurface::new(k, 0.25, a.clone(), SurfaceId::Free(0), 0).unwrap()),
                Some(OffsetSurface::new(k, -0.25, b.clone(), SurfaceId::Free(1), 0).unwrap()),
            ],
            [1.0, -1.0],
            [None, None],
        )
    }

    fn state(curve: Curve, bases: [Surface; 2]) -> CalcState {
        CalcState::new(
            curve,
            Extent1d::from_min_max(0.0, 1.0),
            [Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)],
            [Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 2.0, 0.0)],
            bases,
            FilletGeomId(0),
            false,
        )
    }

    fn line() -> Curve {
        Curve::from(Line::from_points(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            3,
        ))
    }

    fn arc(k: &Kernel) -> Curve {
        Curve::from(
            Ellipse::new_circle(
                k,
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Extent1d::from_min_max(0.0, 90.0),
                2.0,
                &EllipseOptions::default(),
            )
            .unwrap(),
        )
    }

    fn with_cx<R>(k: &Kernel, f: impl FnOnce(&mut Cx<'_>) -> R) -> R {
        let mut target = Brep::new();
        let mut fillets = FilletBrep::new();
        let mut cx = Cx {
            k,
            target: &mut target,
            fillets: &mut fillets,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        f(&mut cx)
    }

    #[test]
    fn analytic_planes_reach_the_cylinder_attempt() {
        let k = Kernel::default();
        let (a, b) = planes();
        let mut fs = solver(&k, &a, &b);
        let (pa, pb) = analytic_planes();
        let mut st = state(line(), [pa, pb]);
        // CalcCylinderFilletGeom and CalcTorusFilletGeom (blend.fillet_solver_p2) run
        // and fail on this bare solver (no fillet geometry): no analytic fillet
        let r = with_cx(&k, |cx| c3_try_analytic(&mut fs, cx, &mut st));
        assert!(matches!(r, Ok(false)), "{r:?}");
    }

    #[test]
    fn analytic_needs_can_make_analytic() {
        let k = Kernel::default();
        let (a, b) = planes();
        // the base solver: OffsetRadiiCanChange TRUE, so CanMakeAnalytic FALSE
        let mut fs = solver(&k, &a, &b).solver;
        let mut st = state(line(), [a, b]);
        let r = with_cx(&k, |cx| c3_try_analytic(&mut fs, cx, &mut st));
        assert!(matches!(r, Ok(false)));
    }

    #[test]
    fn bspline_base_unwraps_one_offset_level() {
        let k = Kernel::default();
        let (a, _) = planes();
        assert!(std::ptr::eq(
            c3_bspline_base(&a, 0).unwrap(),
            std::ptr::from_ref(&a)
        ));

        let once = offset(&k, 0.5, &a);
        let inner = c3_bspline_base(&once, 0).unwrap();
        assert!(matches!(inner.kind(), SurfaceKind::BSpline(_)));

        let twice = offset(&k, 0.5, &once);
        let e = c3_bspline_base(&twice, 1).unwrap_err();
        assert_eq!(
            e,
            fail(SolverFailure::BaseSurfaceNotBSpline {
                side: 1,
                kind: once.type_string(),
            })
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
    }

    #[test]
    fn analytic_through_an_offset_base() {
        let k = Kernel::default();
        let (a, b) = planes();
        let mut fs = solver(&k, &a, &b);
        let (pa, pb) = analytic_planes();
        let mut st = state(line(), [offset(&k, 0.5, &pa), pb]);
        let r = with_cx(&k, |cx| c3_try_analytic(&mut fs, cx, &mut st));
        assert!(matches!(r, Ok(false)), "{r:?}");

        let (pa, pb) = analytic_planes();
        let mut st = state(line(), [pa, offset(&k, 0.5, &offset(&k, 0.5, &pb))]);
        let r = with_cx(&k, |cx| c3_try_analytic(&mut fs, cx, &mut st));
        assert_eq!(
            r.unwrap_err().upstream_status(),
            Some(crate::error::SM_ERR_NULL_POINTER)
        );
    }

    #[test]
    fn trace_setup_extends_the_natural_domains() {
        let k = Kernel::default();
        let (a, b) = planes();
        let mut fs = solver(&k, &a, &b);
        let mut st = state(line(), [a.clone(), b.clone()]);
        let surfaces = with_cx(&k, |cx| c3_trace_setup(&mut fs, cx, &mut st)).unwrap();

        let mut d1 = a.natural_uv_domain_if_built();
        let mut d2 = b.natural_uv_domain_if_built();
        fs.solver.setup_offset_extension(&k, &a, &mut d1).unwrap();
        fs.solver.setup_offset_extension(&k, &b, &mut d2).unwrap();
        assert_eq!(st.trace.domains[0].min, d1.min);
        assert_eq!(st.trace.domains[0].max, d1.max);
        assert_eq!(st.trace.domains[1].min, d2.min);
        assert_eq!(st.trace.domains[1].max, d2.max);
        // the unit square grown by half its size at both ends
        assert_eq!(d1.min, Point2::new(-0.5, -0.5));
        assert_eq!(d1.max, Point2::new(1.5, 1.5));

        for (s, d) in surfaces.iter().zip([0.25, -0.25]) {
            let SurfaceKind::OffsetSurface(o) = s.kind() else {
                panic!("not an offset surface");
            };
            assert_eq!(o.offset_distance(), d);
        }
    }

    /// Upstream's intersector evaluates the solver's own offset surfaces: the trace
    /// copies follow every offset change the solver makes through the adapter.
    #[test]
    fn trace_copies_follow_the_solver_offsets() {
        use crate::blend::fillet_intersector::FilletSolverOps as _;

        let k = Kernel::default();
        let (a, b) = planes();
        let mut fs = solver(&k, &a, &b);
        let mut st = state(line(), [a, b]);
        let dist = |s: &Surface| match s.kind() {
            SurfaceKind::OffsetSurface(o) => o.offset_distance(),
            _ => panic!("not an offset surface"),
        };
        with_cx(&k, |cx| {
            let surfaces = c3_trace_setup(&mut fs, cx, &mut st).unwrap();
            let mut solver = IntersectorSolver {
                ops: &mut fs,
                trace: [&surfaces[0], &surfaces[1]],
                brep: None,
            };
            solver.set_surfaces_to_zero_offset().unwrap();
            assert_eq!(dist(&surfaces[0]), 0.0);
            assert_eq!(dist(&surfaces[1]), 0.0);
            solver.reload_surface_offsets().unwrap();
            assert_eq!(dist(&surfaces[0]), 0.25);
            assert_eq!(dist(&surfaces[1]), -0.25);
        });
    }

    fn extension_distance(k: &Kernel, curve: Curve, before: bool, after: bool) -> f64 {
        let (a, b) = planes();
        let mut fs = solver(k, &a, &b);
        fs.solver.extend_before = before;
        fs.solver.extend_after = after;
        let mut st = state(curve, [a, b]);
        with_cx(k, |cx| {
            let surfaces = c3_trace_setup(&mut fs, cx, &mut st).unwrap();
            let fi = c3_make_intersector(&mut fs, cx.k, &st, &surfaces).unwrap();
            fi.base.base.extension_distance
        })
    }

    #[test]
    fn extension_distance_only_for_an_extended_arc() {
        let k = Kernel::default();
        let default = extension_distance(&k, line(), false, false);
        assert_eq!(extension_distance(&k, line(), true, true), default);
        assert_eq!(extension_distance(&k, arc(&k), false, false), default);
        assert_eq!(extension_distance(&k, arc(&k), true, false), 1.25);
        assert_eq!(extension_distance(&k, arc(&k), false, true), 1.25);
    }

    fn traced(last: IntersectionPointType, before: bool, after: bool) -> (CalcState, Vec<TsRef>) {
        let k = Kernel::default();
        let (a, b) = planes();
        let mut fs = solver(&k, &a, &b);
        fs.solver.extend_before = before;
        fs.solver.extend_after = after;
        let mut st = state(line(), [a, b]);
        let mut p = TsectPnt::new();
        p.point_type = IntersectionPointType::Crossing;
        let r0 = st.store.alloc(p.clone());
        let r1 = st.store.alloc(p.clone());
        p.point_type = last;
        let r2 = st.store.alloc(p);
        st.tsect_pnts = vec![r0, r1, r2];
        with_cx(&k, |cx| c3_trace_start(&mut fs, cx, &mut st)).unwrap();
        (st, vec![r0, r1, r2])
    }

    #[test]
    fn trace_start_keeps_the_order_without_a_tangent_end() {
        let (st, refs) = traced(IntersectionPointType::Crossing, true, false);
        assert_eq!(st.tsect_pnts, refs);
        assert!(!st.trace.reverse_tracing);
        assert_eq!(st.trace.dir, st.pv_start[1]);
        assert_eq!(st.trace.approx_tol_3d, 0.001);
        assert_eq!(st.trace.angle_tol, 0.5);
        assert!(st.trace.extend_before);
        assert!(!st.trace.extend_after);
    }

    #[test]
    fn trace_start_reverses_at_a_tangent_end() {
        let (st, mut refs) = traced(IntersectionPointType::TangentPoint, false, true);
        refs.reverse();
        assert_eq!(st.tsect_pnts, refs);
        assert!(st.trace.reverse_tracing);
        assert_eq!(st.trace.dir, Vec3::new(0.0, -2.0, 0.0));
        // the locals copy the solver's flags (C4 swaps them per pass)
        assert!(!st.trace.extend_before);
        assert!(st.trace.extend_after);
    }

    /// WR-603: two points, the first a tangent point, at uv `(0.2, 0.3)` and
    /// `(0.6, 0.7)` of the first surface; the trace start direction, and the chord
    /// between the points on the first offset surface.
    fn traced_from_tangent_first() -> (Vec3, Vec3) {
        use crate::intersect::surface_intersector::p1::SrfIndex;

        let k = Kernel::default();
        let (a, b) = planes();
        let mut fs = solver(&k, &a, &b);
        let mut st = state(line(), [a, b]);
        let (uv0, uv1) = (Point2::new(0.2, 0.3), Point2::new(0.6, 0.7));
        let mut p = TsectPnt::new();
        p.point_type = IntersectionPointType::TangentPoint;
        *p.uv_pos_mut(SrfIndex::First) = uv0;
        let r0 = st.store.alloc(p.clone());
        p.point_type = IntersectionPointType::Crossing;
        *p.uv_pos_mut(SrfIndex::First) = uv1;
        let r1 = st.store.alloc(p);
        st.tsect_pnts = vec![r0, r1];
        with_cx(&k, |cx| c3_trace_start(&mut fs, cx, &mut st)).unwrap();
        assert_eq!(st.tsect_pnts, vec![r0, r1]);
        assert!(!st.trace.reverse_tracing);
        let from = offset_evaluate_point(&k, &mut fs, 0, uv0).unwrap();
        let to = offset_evaluate_point(&k, &mut fs, 0, uv1).unwrap();
        (st.trace.dir, to - from)
    }

    #[test]
    fn trace_from_a_tangent_first_point_starts_toward_the_next() {
        let (dir, chord) = traced_from_tangent_first();
        assert_eq!(dir, chord);
        assert!(chord.length() > 0.1, "{chord:?}");
        // not the filleted edge's start tangent, which upstream starts along
        assert_ne!(dir, state(line(), planes().into()).pv_start[1]);
    }

    #[test]
    fn trace_start_with_no_points() {
        let k = Kernel::default();
        let (a, b) = planes();
        let mut fs = solver(&k, &a, &b);
        let mut st = state(line(), [a, b]);
        with_cx(&k, |cx| c3_trace_start(&mut fs, cx, &mut st)).unwrap();
        assert!(st.tsect_pnts.is_empty());
        assert!(!st.trace.reverse_tracing);
        assert_eq!(st.trace.dir, st.pv_start[1]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
