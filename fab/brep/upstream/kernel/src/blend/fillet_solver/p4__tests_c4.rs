
    use super::*;
    use crate::curve::line::Line;
    use crate::nurbs::b_spline_surface::BSplineSurface;

    fn bilinear(p: [[f64; 3]; 4]) -> Surface {
        let [a, b, c, d] = p.map(Vec3::from);
        Surface::from(BSplineSurface::create_bilinear_surface(a, b, c, d).unwrap())
    }

    fn surfaces() -> [Surface; 2] {
        [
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
        ]
    }

    fn state(params: &[f64]) -> CalcState {
        let line = Line::from_points(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), 3);
        let pv = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)];
        let mut st = CalcState::new(
            Curve::from(line),
            Extent1d::from_min_max(0.0, 1.0),
            pv,
            pv,
            surfaces(),
            FilletGeomId(0),
            false,
        );
        for &t in params {
            let mut p = TsectPnt::new();
            p.curve_parameter = t;
            let r = st.store.alloc(p);
            st.tsect_pnts.push(r);
        }
        st
    }

    #[test]
    fn missed_point_skips_the_first_and_finds_the_first_negative() {
        let fillets = FilletBrep::new();
        let st = state(&[-1.0, 0.5, -BIG, 2.0, -3.0]);
        assert_eq!(
            c4_first_missed_point(&st.store, &fillets, &st.tsect_pnts).unwrap(),
            Some(2)
        );
        let st = state(&[-1.0, 0.0, 2.0]);
        assert_eq!(
            c4_first_missed_point(&st.store, &fillets, &st.tsect_pnts).unwrap(),
            None
        );
        let st = state(&[]);
        assert_eq!(
            c4_first_missed_point(&st.store, &fillets, &st.tsect_pnts).unwrap(),
            None
        );
        // a dangling handle is reported, not skipped
        assert!(
            c4_first_missed_point(&st.store, &fillets, &[TsRef::Local(0), TsRef::Local(9)])
                .is_err()
        );
    }

    const BIG: f64 = crate::math::BIG_DOUBLE;

    #[test]
    fn next_t_keeps_the_upstream_operation_order() {
        let (t, skip) = (0.3, -0.07);
        for ii in 0..20_u32 {
            let expected = t + skip * (1.0 + 0.1 * f64::from(ii));
            assert_eq!(c4_next_t(t, skip, ii).to_bits(), expected.to_bits());
        }
        assert_eq!(c4_next_t(1.0, 0.5, 0), 1.5);
    }

    #[test]
    fn trace_swaps_reversed_flags_then_defers_in_cusp_recovery() {
        use crate::blend::fillet_geom::p1::FilletGeom;

        let k = Kernel::default();
        let mut solver = FilletSolver::new(1.0e-5, 0.01, 0.01);
        solver.extend_before = true;
        solver.extend_after = false;
        let mut target = Brep::new();
        let mut fillets = FilletBrep::new();
        let g = fillets.add_geom(FilletGeom::new(&k, None, FilletGeomType::Default).unwrap());
        solver.fillet_geoms.push(g);
        let mut cx = Cx {
            k: &k,
            target: &mut target,
            fillets: &mut fillets,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let mut st = state(&[0.0, -1.0, 1.0]);
        st.trace.reverse_tracing = true;
        st.trace.extend_before = true;
        st.trace.extend_after = false;
        let s = surfaces();
        let d = Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0);
        let mut fi: TraceIntersector<'_> =
            FilletIntersector::new(&k, &s[0], &d, &s[1], &d, None).unwrap();

        // DoPointIntersection fails on these unprepared points (a tracing failure, not
        // a return), point 1 stays missed, and the cusp recovery finds no centre line
        // on the last geometry: RecordFilletError's status is ignored, then
        // SM_ERR_NULL_POINTER.
        let e = c4_trace(&mut solver, &mut cx, &mut st, &mut fi).unwrap_err();
        assert_eq!(e, fail(SolverFailure::NoCenterLineTraced));
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        // bExtendBefore = m_bExtendAfter, then TRUE for the missed point;
        // bExtendAfter = m_bExtendBefore
        assert!(st.trace.extend_before);
        assert!(st.trace.extend_after);
        assert_eq!(
            solver.status,
            super::super::p1::FilStatus::SurfTracingFailure
        );
        // RemoveAt(0, 1)
        assert_eq!(st.tsect_pnts.len(), 2);
        assert!(fi.self_intersect());
    }

    /// tangency-labs/solidcraft#16686, two passes through `c4_trace`: the first pass's
    /// flush left its geometry unmade and point 1 is missed, so the next pass would start
    /// from the cusp recovery, which reads that geometry's (stale or missing) centre line.
    /// The trace fails with the first pass's error before the recovery runs.
    #[test]
    fn an_unmade_geometry_is_refused_before_the_cusp_recovery() {
        use crate::blend::fillet_geom::p1::FilletGeom;
        use crate::blend::fillet_intersector::FlushOutcome;

        let k = Kernel::default();
        let mut solver = FilletSolver::new(1.0e-5, 0.01, 0.01);
        solver.extend_before = true;
        solver.extend_after = false;
        let mut target = Brep::new();
        let mut fillets = FilletBrep::new();
        let g = fillets.add_geom(FilletGeom::new(&k, None, FilletGeomType::Default).unwrap());
        solver.fillet_geoms.push(g);
        let mut cx = Cx {
            k: &k,
            target: &mut target,
            fillets: &mut fillets,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let mut st = state(&[0.0, -1.0, 1.0]);
        st.trace.reverse_tracing = true;
        st.trace.extend_before = true;
        st.trace.extend_after = false;
        let s = surfaces();
        let d = Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0);
        let mut fi: TraceIntersector<'_> =
            FilletIntersector::new(&k, &s[0], &d, &s[1], &d, None).unwrap();
        // as the first pass's flush would leave it
        fi.set_flush_outcome(FlushOutcome {
            unmade: true,
            made: false,
        });
        let e = c4_trace(&mut solver, &mut cx, &mut st, &mut fi).unwrap_err();
        // the pass's own error, not the recovery's missing centre line
        assert_ne!(e, fail(SolverFailure::NoCenterLineTraced));
        assert!(!e.is_unported_or_cancelled(), "{e:?}");
        // the missed point was dropped (RemoveAt(0, 1)), the recovery never ran
        assert_eq!(st.tsect_pnts.len(), 2);
        assert!(!fi.self_intersect());
    }

    /// The pass sequences of `UnmadeGeometry` (the coverage of the multi-pass cases: no
    /// `c4_trace` fixture here makes a pass that returns Ok without flushing, or a flush
    /// that succeeds). tangency-labs/solidcraft#16686: a failed flush is spent only when a later flush
    /// makes the geometry (each pass flushes into the same one), and is refused before a
    /// cusp recovery would read its stale centre line, or at the end.
    #[test]
    fn an_unmade_geometry_fails_unless_a_later_flush_makes_it() {
        let skin = || SolidError::blend_failed(OP, "skin");
        let skin2 = || SolidError::blend_failed(OP, "skin again");
        let traced = || SolidError::blend_failed(OP, "traced");
        // a failed flush, then a final pass whose flush makes the geometry: success
        let mut u = UnmadeGeometry::default();
        u.after_pass(true, false, Err(skin()));
        u.after_pass(false, true, Ok(()));
        assert!(u.finish().is_ok());
        // a failed flush, then an Ok pass that never flushed (its trace failed): kept
        let mut u = UnmadeGeometry::default();
        u.after_pass(true, false, Err(skin()));
        u.after_pass(false, false, Ok(()));
        assert_eq!(u.finish().unwrap_err(), skin());
        let mut u = UnmadeGeometry::default();
        u.after_pass(true, false, Err(skin()));
        u.after_pass(false, false, Ok(()));
        assert_eq!(u.before_cusp_recovery().unwrap_err(), skin());
        // a failed flush, then a pass that flushes and fails later (joining): spent
        let mut u = UnmadeGeometry::default();
        u.after_pass(true, false, Err(skin()));
        u.after_pass(false, true, Err(traced()));
        assert!(u.finish().is_ok());
        // a failed flush followed by a cusp recovery: refused before it
        let mut u = UnmadeGeometry::default();
        u.after_pass(true, false, Err(skin()));
        assert_eq!(u.before_cusp_recovery().unwrap_err(), skin());
        // fail, then a made geometry, then a cusp recovery: the recovery may run
        let mut u = UnmadeGeometry::default();
        u.after_pass(true, false, Err(skin()));
        u.after_pass(false, true, Ok(()));
        assert!(u.before_cusp_recovery().is_ok());
        assert!(u.finish().is_ok());
        // two failed flushes in a row: the latest, whose geometry is left
        let mut u = UnmadeGeometry::default();
        u.after_pass(true, false, Err(skin()));
        u.after_pass(true, false, Err(skin2()));
        assert_eq!(u.finish().unwrap_err(), skin2());
        // a flush made, then another failed in the same pass: the failure came last
        let mut u = UnmadeGeometry::default();
        u.after_pass(true, true, Err(skin()));
        assert_eq!(u.finish().unwrap_err(), skin());
        // the last pass's flush fails after a good pass: refused
        let mut u = UnmadeGeometry::default();
        u.after_pass(false, true, Ok(()));
        u.after_pass(true, false, Err(skin()));
        assert_eq!(u.finish().unwrap_err(), skin());
        // a later tracing failure (no flush) does not spend it
        let mut u = UnmadeGeometry::default();
        u.after_pass(true, false, Err(skin()));
        u.after_pass(false, false, Err(traced()));
        assert_eq!(u.finish().unwrap_err(), skin());
        // tracing failures alone: success, as upstream
        let mut u = UnmadeGeometry::default();
        u.after_pass(false, false, Err(traced()));
        assert!(u.before_cusp_recovery().is_ok());
        assert!(u.finish().is_ok());
    }

    /// tangency-labs/solidcraft#16686, through `c4_trace`: with every point processed, a
    /// failed `DoPointIntersection` that left no unmade geometry is success, as upstream,
    /// and a failure status left by an earlier solve does not fail the trace; the pass's
    /// flush flags do (`tests/issue_16686_fillet_surface_not_skinned.rs` runs a real
    /// skinning failure).
    #[test]
    fn a_trace_fails_only_for_its_own_unmade_geometry() {
        use super::super::p1::FilStatus;
        use crate::blend::fillet_geom::p1::FilletGeom;

        // `flags`: the intersector's flush flags as the pass's flush would leave them
        let run = |status: FilStatus, flags: (bool, bool)| {
            let k = Kernel::default();
            let mut solver = FilletSolver::new(1.0e-5, 0.01, 0.01);
            solver.status = status;
            let mut target = Brep::new();
            let mut fillets = FilletBrep::new();
            let g = fillets.add_geom(FilletGeom::new(&k, None, FilletGeomType::Default).unwrap());
            solver.fillet_geoms.push(g);
            let mut cx = Cx {
                k: &k,
                target: &mut target,
                fillets: &mut fillets,
                solvers: GeometrySolvers::Indexed(&[]),
                error_info: None,
            };
            // no point missed: the loop ends after its first pass
            let mut st = state(&[0.0, 0.5, 1.0]);
            let s = surfaces();
            let d = Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0);
            let mut fi: TraceIntersector<'_> =
                FilletIntersector::new(&k, &s[0], &d, &s[1], &d, None).unwrap();
            fi.set_flush_outcome(crate::blend::fillet_intersector::FlushOutcome {
                unmade: flags.0,
                made: flags.1,
            });
            let result = c4_trace(&mut solver, &mut cx, &mut st, &mut fi);
            (result, solver.status)
        };
        // a tracing failure that left no unmade geometry: success, as upstream
        let (result, status) = run(FilStatus::Unprocessed, (false, false));
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(status, FilStatus::SurfTracingFailure);
        // a stale failure status alone does not fail it
        let (result, status) = run(FilStatus::SurfSkinningFailure, (false, false));
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(status, FilStatus::SurfSkinningFailure);
        // the pass's flush left its geometry unmade: the trace fails with the pass's error
        let (result, _) = run(FilStatus::Unprocessed, (true, false));
        let (traced, _) = run(FilStatus::Unprocessed, (false, false));
        assert!(traced.is_ok());
        let error = result.unwrap_err();
        assert!(!error.is_unported_or_cancelled(), "{error:?}");
        // a flush that made it first, then the failing one: still fails
        assert!(run(FilStatus::Unprocessed, (true, true)).0.is_err());
        // a flush that made it: success
        assert!(run(FilStatus::Unprocessed, (false, true)).0.is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
