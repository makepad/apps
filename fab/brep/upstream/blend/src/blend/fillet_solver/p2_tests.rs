
    use super::*;

    /// The error the mock solvers' `LoadInitialValues` returns.
    fn mock_err() -> SolidError {
        fail(SolverFailure::BaseSolverMethod(
            crate::error::blend::BaseSolverMethod::LoadInitialValues,
        ))
    }
    use crate::blend::fillet_custom_solver::SurfaceId;
    use crate::blend::fillet_geom::p1::{FilletEdgeuse, FilletVertexuse};
    use crate::blend::fillet_solver::p1::{FilletExecutiveRef, OffsetSurfaceSlot};
    use crate::intersect::point_class::ClassObjectKind;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::offset_surface::SS_UNKNOWN;
    use crate::topology::Edgeuse;
    use crate::topology::Vertexuse;
    use crate::topology::VertexuseOwner;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(u32);

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Edge
        }
    }

    struct JacobianSizeOps {
        solver: FilletSolver,
        size: usize,
        extension_calls: std::cell::Cell<usize>,
        loaded_dimension: std::cell::Cell<Option<usize>>,
        loaded_edge_interval: std::cell::Cell<Option<(f64, f64)>>,
    }

    impl FilletSolverOps for JacobianSizeOps {
        fn solver(&self) -> &FilletSolver {
            &self.solver
        }

        fn solver_mut(&mut self) -> &mut FilletSolver {
            &mut self.solver
        }

        fn jacobian_size(&self) -> Result<usize> {
            Ok(self.size)
        }

        fn setup_offset_extension(
            &self,
            _k: &Kernel,
            _surface: &Surface,
            _domain: &mut Extent2d,
        ) -> Result<()> {
            self.extension_calls.set(self.extension_calls.get() + 1);
            Ok(())
        }

        fn load_initial_values(
            &mut self,
            _k: &Kernel,
            _brep: Option<&mut Brep>,
            _do_surf2_calcs: bool,
            _rail_index: usize,
            _surface1: &mut OffsetSurface,
            _surface1_index: usize,
            intervals: &mut ExtentNd,
            _periodicities: &mut Vec<bool>,
            _guess_t: &mut Vec<f64>,
        ) -> Result<Option<crate::blend::fillet_custom_solver::InitialValues>> {
            self.loaded_dimension.set(Some(intervals.dimension()));
            self.loaded_edge_interval
                .set(intervals.get(0).map(|i| (i.min(), i.max())));
            Err(mock_err())
        }
    }

    fn jacobian_size_ops(k: &Kernel, size: usize) -> JacobianSizeOps {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(1.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 1.0, 0.0, NOW),
            ],
        ];
        let base = Surface::from(BSplineSurface::from_nurb(
            crate::nurbs::srf_basic::Surface::new(
                net,
                1,
                1,
                vec![0.0, 0.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            false,
        ));
        let mut solver = FilletSolver::new(1e-6, 0.1, 0.01);
        for rail in 0..2 {
            let offset = OffsetSurface::new(
                k,
                0.1,
                base.clone(),
                SurfaceId::Free(rail as u32),
                SS_UNKNOWN,
            )
            .unwrap();
            solver
                .set_surface(
                    rail,
                    Some(OffsetSurfaceSlot {
                        key: rail as u64,
                        surface: offset,
                    }),
                )
                .unwrap();
        }
        JacobianSizeOps {
            solver,
            size,
            extension_calls: std::cell::Cell::new(0),
            loaded_dimension: std::cell::Cell::new(None),
            loaded_edge_interval: std::cell::Cell::new(None),
        }
    }

    /// The parameter interval of a side edge use that `RailEdgeuseIntersect` loads,
    /// with `fillet_trace_reaches_rails`, on a 10 cube: the filleted edge is the top front edge (0,0,10)-(10,0,10). The side
    /// edge is the top left edge, (0,0,10)-(0,10,10), which meets it at the corner (0,0,10),
    /// or, with `at_corner` false, the top back edge, (0,10,10)-(10,10,10), which does not.
    /// Returns the loaded interval, the side edge use's natural interval, and the end of
    /// it (0 start, 1 end) at the corner, if any.
    fn run_on_interval(at_corner: bool) -> ((f64, f64), (f64, f64), Option<usize>) {
        use crate::primitive::api_primitives::create_box;
        use crate::topology::vertex;
        let mut k = Kernel::default();
        k.fixes.fillet_trace_reaches_rails = true;
        let mut ops = jacobian_size_ops(&k, 2);
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let ends = |b: &Brep, e: EdgeId| {
            let (s, t) = edge::start_end_vertices(b, e).unwrap();
            (
                vertex::point(b, s.unwrap()).unwrap(),
                vertex::point(b, t.unwrap()).unwrap(),
            )
        };
        let find = |b: &Brep, p: Point3, q: Point3| {
            b.edge_list()
                .iter()
                .copied()
                .find(|&e| {
                    let (s, t) = ends(b, e);
                    (s == p && t == q) || (s == q && t == p)
                })
                .unwrap()
        };
        let corner = Point3::new(0.0, 0.0, 10.0);
        let filleted = find(&b, corner, Point3::new(10.0, 0.0, 10.0));
        let side = if at_corner {
            find(&b, corner, Point3::new(0.0, 10.0, 10.0))
        } else {
            find(
                &b,
                Point3::new(0.0, 10.0, 10.0),
                Point3::new(10.0, 10.0, 10.0),
            )
        };
        let filleted_eu = edge::edgeuses(&b, filleted, None, None).unwrap()[0];
        let side_eu = edge::edgeuses(&b, side, None, None).unwrap()[0];
        ops.solver.edgeuses = [Some(filleted_eu), None];
        let (s, t) = ends(&b, side);
        let corner_end = if s == corner {
            Some(0)
        } else if t == corner {
            Some(1)
        } else {
            None
        };
        let mut tsect = TsectPnt::default();
        let result =
            FilletSolver::rail_edgeuse_intersect(&mut ops, &k, &mut b, 0, side_eu, 0.5, &mut tsect);
        assert_eq!(
            result,
            Err(mock_err()),
            "the mock's LoadInitialValues fails"
        );
        let natural = eu::uv_trim_curve(&b, side_eu)
            .unwrap()
            .0
            .unwrap()
            .natural_interval();
        (
            ops.loaded_edge_interval.get().expect("intervals loaded"),
            (natural.min(), natural.max()),
            corner_end,
        )
    }

    /// WR-643 (the SolidCraft fork's tangency-labs/smlib@7224896): the side edge runs on
    /// past its far end only, never behind the filleted edge's vertex (where the fork's
    /// knife-edge round took the ball's mirror image); a side edge that does not meet the
    /// filleted edge runs on past both ends (WR-610).
    #[test]
    fn wr643_side_edge_runs_on_past_its_far_end_only() {
        // never behind the corner
        let ((lo, hi), (a, z), corner_end) = run_on_interval(true);
        let corner_end = corner_end.expect("the side edge meets the filleted edge");
        let past = if corner_end == 0 {
            assert_eq!(lo, a);
            hi - z
        } else {
            assert_eq!(hi, z);
            a - lo
        };
        assert!(
            past > 0.0,
            "the side edge runs on: {lo}..{hi} from {a}..{z}"
        );
        // a side edge with no end on the filleted edge still runs on past both
        let ((lo, hi), (a, z), none) = run_on_interval(false);
        assert_eq!(none, None);
        assert_eq!((lo, hi), (a - past, z + past));
    }

    /// WR-654 (#1981): a side edge's degree-1 B-spline UV trim clamps the parameter to
    /// its natural interval, so past its start it gives the start point, where a line
    /// trim runs on; `continue_bspline_trim_past_its_ends` (what `RailEdgeuseIntersect`
    /// applies to its copy of a widened trim) makes it
    /// run on along its line past both ends, and leaves its points inside and a line
    /// trim as they were.
    #[test]
    fn wr654_widened_bspline_trim_runs_on_along_its_line() {
        let k = Kernel::default();
        let (b, side_eu) = edgeuse_with_uv_trim();
        let stored = eu::uv_trim_curve(&b, side_eu).unwrap().0.unwrap().clone();
        assert!(matches!(
            stored.kind(),
            crate::curve::curve::CurveKind::BSpline(_)
        ));
        let at = |c: &Curve, t: f64| c.evaluate_point(&k, t).unwrap();
        // as stored (and without the flag): clamped to the trim's ends
        assert_eq!(at(&stored, -0.5), Point3::new(0.0, 0.0, 0.0));
        assert_eq!(at(&stored, 1.5), Point3::new(1.0, 0.0, 0.0));
        let mut on = stored.clone();
        continue_bspline_trim_past_its_ends(&mut on);
        assert_eq!(at(&on, -0.5), Point3::new(-0.5, 0.0, 0.0));
        assert_eq!(at(&on, 1.5), Point3::new(1.5, 0.0, 0.0));
        for t in [0.0, 0.25, 1.0] {
            assert_eq!(at(&on, t), at(&stored, t));
        }
        // the edge use's own trim is untouched
        assert_eq!(
            at(eu::uv_trim_curve(&b, side_eu).unwrap().0.unwrap(), -0.5),
            Point3::new(0.0, 0.0, 0.0)
        );
        // a line trim runs on already and is left as it is
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let line = Curve::from(
            line_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0), &ivl).unwrap(),
        );
        let mut line_on = line.clone();
        continue_bspline_trim_past_its_ends(&mut line_on);
        for t in [-0.5, 0.5, 1.5] {
            assert_eq!(at(&line_on, t), at(&line, t));
        }
        assert_eq!(at(&line, -0.5), Point3::new(-0.5, 0.0, 0.0));
    }

    fn edgeuse_with_uv_trim() -> (Brep, EdgeuseId) {
        let mut b = Brep::new();
        let v0 = b.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let v1 = b.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
        let edge = b.add_edge(v0, v1).unwrap();
        b.edge_mut(edge).unwrap().interval = Extent1d::from_min_max(0.0, 1.0);
        let uv = Curve::from(BSplineCurve::from_nurb(
            crate::nurbs::crv_basic::Curve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(1.0, 0.0, 0.0, NOW),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            2,
            false,
        ));
        let edgeuse = b
            .add_edgeuse_record(Edgeuse {
                edge: Some(edge),
                orientation: OrientType::Same,
                uv_trim_curve: Some(uv),
                ..Edgeuse::default()
            })
            .unwrap();
        b.edge_mut(edge).unwrap().edgeuses.push(edgeuse);
        (b, edgeuse)
    }

    #[test]
    fn rail_edgeuse_jacobian_size_overflow_returns_invalid_input_before_outputs_change() {
        let k = Kernel::default();
        let mut ops = jacobian_size_ops(&k, usize::MAX);
        let (mut b, side_eu) = edgeuse_with_uv_trim();
        let mut tsect = TsectPnt {
            curve_parameter: 0.375,
            ..TsectPnt::default()
        };
        let before = tsect.clone();
        let result =
            FilletSolver::rail_edgeuse_intersect(&mut ops, &k, &mut b, 0, side_eu, 0.5, &mut tsect);
        assert_eq!(
            result,
            Err(invalid("Jacobian size overflows with edge-use parameter"))
        );
        assert_eq!(tsect, before);
        assert_eq!(ops.extension_calls.get(), 0);
        assert_eq!(ops.loaded_dimension.get(), None);
    }

    #[test]
    fn rail_edgeuse_normal_jacobian_size_reaches_load_initial_values_with_added_dimension() {
        let k = Kernel::default();
        let mut ops = jacobian_size_ops(&k, 4);
        let (mut b, side_eu) = edgeuse_with_uv_trim();
        let result = FilletSolver::rail_edgeuse_intersect(
            &mut ops,
            &k,
            &mut b,
            0,
            side_eu,
            0.5,
            &mut TsectPnt::default(),
        );
        assert_eq!(result, Err(mock_err()));
        assert_eq!(ops.extension_calls.get(), 1);
        assert_eq!(ops.loaded_dimension.get(), Some(5));
    }

    #[test]
    fn rail_rail_jacobian_sum_overflow_and_below_two_are_invalid_input_before_callbacks() {
        let k = Kernel::default();
        for (left_size, right_size, reason) in [
            (usize::MAX, 1, "Jacobian sizes sum overflows"),
            (usize::MAX, 2, "Jacobian sizes sum overflows"),
            (usize::MAX, 3, "Jacobian sizes sum overflows"),
            (1, usize::MAX, "Jacobian sizes sum overflows"),
            (2, usize::MAX, "Jacobian sizes sum overflows"),
            (3, usize::MAX, "Jacobian sizes sum overflows"),
            (0, 0, "Jacobian sizes sum below 2"),
            (0, 1, "Jacobian sizes sum below 2"),
            (1, 0, "Jacobian sizes sum below 2"),
        ] {
            let mut ops = jacobian_size_ops(&k, left_size);
            let mut other = jacobian_size_ops(&k, right_size);
            let mut tsect = TsectPnt {
                curve_parameter: 0.25,
                ..TsectPnt::default()
            };
            let mut other_tsect = TsectPnt {
                curve_parameter: 0.75,
                ..TsectPnt::default()
            };
            let tsect_before = tsect.clone();
            let other_tsect_before = other_tsect.clone();
            let result = FilletSolver::rail_rail_intersect(
                &mut ops,
                &mut other,
                &k,
                None,
                Point2::new(0.5, 0.5),
                0,
                0,
                &mut tsect,
                &mut other_tsect,
                true,
            );
            assert_eq!(result, Err(invalid(reason)));
            assert_eq!(ops.extension_calls.get(), 0);
            assert_eq!(other.extension_calls.get(), 0);
            assert_eq!(ops.loaded_dimension.get(), None);
            assert_eq!(other.loaded_dimension.get(), None);
            assert_eq!(tsect, tsect_before);
            assert_eq!(other_tsect, other_tsect_before);
        }
    }

    #[test]
    fn rail_rail_normal_jacobian_sizes_reach_load_initial_values_with_combined_dimension() {
        let k = Kernel::default();
        let mut ops = jacobian_size_ops(&k, 4);
        let mut other = jacobian_size_ops(&k, 5);
        let mut tsect = TsectPnt::default();
        let mut other_tsect = TsectPnt::default();
        let result = FilletSolver::rail_rail_intersect(
            &mut ops,
            &mut other,
            &k,
            None,
            Point2::new(0.5, 0.5),
            0,
            0,
            &mut tsect,
            &mut other_tsect,
            true,
        );
        assert_eq!(result, Err(mock_err()));
        assert_eq!(ops.extension_calls.get(), 1);
        assert_eq!(other.extension_calls.get(), 0);
        assert_eq!(ops.loaded_dimension.get(), Some(7));
    }

    /// A pseudo B-rep with one rail edge (two fillet vertices with edge and vertex uses)
    /// and, when given, an original face for the rail.
    fn pseudo_with_rail(
        k: &Kernel,
        start_processed: bool,
        end_processed: bool,
        with_face: bool,
    ) -> (FilletBrep, EdgeId) {
        let mut pseudo = FilletBrep::new();
        let mut v = Vec::new();
        for (i, processed) in [start_processed, end_processed].into_iter().enumerate() {
            let id = pseudo
                .brep_mut()
                .add_vertex(Point3::new(i as f64, 0.0, 0.0))
                .unwrap();
            let mut fv = FilletVertex::new(k, None);
            if processed {
                fv.set_status(FilStatus::Processed);
            }
            pseudo.insert_fillet_vertex(id, fv);
            v.push(id);
        }
        let rail = pseudo.new_fillet_edge(v[0], v[1], None).unwrap();
        pseudo
            .fillet_edge_mut(rail)
            .unwrap()
            .set_fillet_edge_type(FilletEdgeType::Rail);
        let eu1 = pseudo
            .brep_mut()
            .add_edgeuse_record(Edgeuse::default())
            .unwrap();
        let eu2 = pseudo
            .brep_mut()
            .add_edgeuse_record(Edgeuse::default())
            .unwrap();
        for (eu, vert, orient) in [
            (eu1, v[0], OrientType::Same),
            (eu2, v[1], OrientType::Opposite),
        ] {
            let vu = pseudo
                .brep_mut()
                .add_vertexuse_record(Vertexuse::default())
                .unwrap();
            let r = pseudo.brep_mut().edgeuse_mut(eu).unwrap();
            r.edge = Some(rail);
            r.orientation = orient;
            r.vertexuse = Some(vu);
            let u = pseudo.brep_mut().vertexuse_mut(vu).unwrap();
            u.vertex = Some(vert);
            u.owner = VertexuseOwner::Edgeuse(Some(eu));
            pseudo
                .brep_mut()
                .vertex_mut(vert)
                .unwrap()
                .vertexuses
                .push(vu);
            pseudo.insert_fillet_edgeuse(eu, FilletEdgeuse::default());
            pseudo.insert_fillet_vertexuse(vu, FilletVertexuse::new());
        }
        pseudo.brep_mut().edge_mut(rail).unwrap().edgeuses = vec![eu1, eu2];
        if with_face {
            let shell = pseudo.brep_mut().add_shell().unwrap();
            let face = pseudo.brep_mut().add_face(shell).unwrap();
            pseudo
                .fillet_edge_mut(rail)
                .unwrap()
                .set_original_face(Some(face));
        }
        (pseudo, rail)
    }

    /// A classification of `n` intervals whose ends take the given classes (an edge
    /// handle for `PointClassType::Edge`).
    fn classification(
        k: &Kernel,
        ends: &[(PointClassType, PointClassType)],
    ) -> CurveClassification<H> {
        let mut cc = CurveClassification::<H>::new(k);
        cc.set_size(k, ends.len()).unwrap();
        for (i, (s, e)) in ends.iter().enumerate() {
            let ivl = cc.at_mut(i).unwrap();
            ivl.interval = Extent1d::from_min_max(i as f64, i as f64 + 1.0);
            let obj = |c: &PointClassType| (*c == PointClassType::Edge).then_some(H(i as u32));
            ivl.start.set_class_object(*s, obj(s));
            ivl.end.set_class_object(*e, obj(e));
        }
        cc
    }

    fn run(
        k: &Kernel,
        pseudo: &FilletBrep,
        rail: EdgeId,
        cc: &CurveClassification<H>,
        io: &mut RolloverSideEdge,
    ) -> Result<()> {
        let uv = Curve::from(
            BSplineCurve::create_line_segment(
                3,
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
            )
            .unwrap(),
        );
        let surface = Surface::from(Plane::from_normal(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ));
        let mut target = Brep::new();
        let edge_of = |h: H| Some(EdgeId::from_index(h.0));
        find_rollover_side_edge(
            k,
            pseudo,
            &mut target,
            cc,
            rail,
            &uv,
            &surface,
            true,
            1.0e-3,
            &edge_of,
            io,
        )
    }

    #[test]
    fn rollover_needs_the_rails_original_face() {
        let k = Kernel::default();
        let (pseudo, rail) = pseudo_with_rail(&k, true, true, false);
        let cc = classification(&k, &[(PointClassType::Edge, PointClassType::Unknown)]);
        let r = run(&k, &pseudo, rail, &cc, &mut RolloverSideEdge::default());
        // GetOriginalFace is NER'd: a null pointer, not an unported stub
        let e = r.unwrap_err();
        assert_eq!(e.upstream_status(), Some(1006));
        assert!(
            matches!(e.blend_failure(), Some(&BlendFailure::Defect { .. })),
            "{e:?}"
        );
    }

    #[test]
    fn rollover_skips_the_unclassified_first_interval_of_an_unprocessed_start() {
        let k = Kernel::default();
        let (pseudo, rail) = pseudo_with_rail(&k, false, true, true);
        // interval 0 starts unclassified (skipped: IsProcessed false); the last one
        // does not start on an edge: SM_ERR, with the index advanced past the skip
        let cc = classification(
            &k,
            &[
                (PointClassType::Unknown, PointClassType::Unknown),
                (PointClassType::Unknown, PointClassType::Unknown),
            ],
        );
        let mut io = RolloverSideEdge::default();
        let r = run(&k, &pseudo, rail, &cc, &mut io);
        assert_eq!(r.unwrap_err().upstream_status(), Some(1001));
        assert_eq!(io.curr_index, 1);
        assert!(!io.trim_side_faces);

        // a processed start is not skipped: the first (last) interval is then judged
        let (pseudo, rail) = pseudo_with_rail(&k, true, true, true);
        let mut io = RolloverSideEdge::default();
        assert!(run(&k, &pseudo, rail, &cc, &mut io).is_err());
        assert_eq!(io.curr_index, 0);
    }

    #[test]
    fn rollover_ending_on_an_unprocessed_end_vertex_returns_without_a_side_edge() {
        let k = Kernel::default();
        let (pseudo, rail) = pseudo_with_rail(&k, true, false, true);
        let cc = classification(&k, &[(PointClassType::Edge, PointClassType::Unknown)]);
        let mut io = RolloverSideEdge::default();
        run(&k, &pseudo, rail, &cc, &mut io).unwrap();
        assert!(io.side_edge.is_none() && !io.trim_side_faces);

        // a processed end vertex goes on to the side edge's tangency test, which needs
        // the side edge in the target B-rep (here: a dangling id)
        let (pseudo, rail) = pseudo_with_rail(&k, true, true, true);
        let r = run(&k, &pseudo, rail, &cc, &mut RolloverSideEdge::default());
        assert!(r.is_err() && !r.unwrap_err().is_unported());
    }

    #[test]
    fn rollover_before_the_last_interval_needs_an_edge_end() {
        let k = Kernel::default();
        let (pseudo, rail) = pseudo_with_rail(&k, true, true, true);
        let cc = classification(
            &k,
            &[
                (PointClassType::Edge, PointClassType::Unknown),
                (PointClassType::Edge, PointClassType::Edge),
            ],
        );
        let r = run(&k, &pseudo, rail, &cc, &mut RolloverSideEdge::default());
        assert_eq!(r.unwrap_err().upstream_status(), Some(1001));
    }

    #[test]
    fn cliff_side_geometry_runs_until_its_unported_callees() {
        let k = Kernel::default();
        let (mut pseudo, rail) = pseudo_with_rail(&k, true, true, true);
        let mut s = FilletSolver::new(1e-6, 0.1, 0.01);
        // without an executive upstream dereferences NULL
        let target = Brep::new();
        let r = s.create_cliff_roll_over_side_fg(
            &k,
            &target,
            &mut pseudo,
            FilletSolverId(0),
            rail,
            EdgeId::from_index(0),
            FaceId::from_index(0),
            true,
            0.0,
        );
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
        // trimming with an executive: the original face becomes the side face, which the
        // target B-rep lacks (a dangling id), before any stub is reached
        s.executive = Some(FilletExecutiveRef);
        let r = s.create_cliff_roll_over_side_fg(
            &k,
            &target,
            &mut pseudo,
            FilletSolverId(0),
            rail,
            EdgeId::from_index(0),
            FaceId::from_index(0),
            true,
            0.0,
        );
        assert!(r.is_err() && !r.unwrap_err().is_unported());
    }

    #[test]
    fn cliff_side_geometry_builds_patch_and_new_rail_on_side_edge() {
        use crate::topology::Face;

        let k = Kernel::default();
        let (mut pseudo, rail) = pseudo_with_rail(&k, true, true, true);
        let fe1 = pseudo
            .brep()
            .edge(rail)
            .unwrap()
            .edgeuses
            .first()
            .copied()
            .unwrap();
        pseudo.insert_fillet_edgeuse(fe1, FilletEdgeuse::default());
        let fe2 = pseudo
            .brep()
            .edge(rail)
            .unwrap()
            .edgeuses
            .get(1)
            .copied()
            .unwrap();
        pseudo.insert_fillet_edgeuse(fe2, FilletEdgeuse::default());

        let mut target = Brep::new();
        let tv0 = target.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let tv1 = target.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
        let side_edge = target
            .add_edge_record(crate::topology::Edge {
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-6,
                curve: Some(Curve::from(
                    BSplineCurve::create_line_segment(
                        3,
                        Point3::new(0.0, 0.0, 0.0),
                        Point3::new(1.0, 0.0, 0.0),
                    )
                    .unwrap(),
                )),
                ..crate::topology::Edge::new([tv0, tv1])
            })
            .unwrap();
        let shell = target.add_shell().unwrap();
        let c0 = BSplineCurve::create_line_segment(
            3,
            Point3::new(-1.0, -1.0, 0.0),
            Point3::new(2.0, -1.0, 0.0),
        )
        .unwrap();
        let c1 = BSplineCurve::create_line_segment(
            3,
            Point3::new(-1.0, 2.0, 0.0),
            Point3::new(2.0, 2.0, 0.0),
        )
        .unwrap();
        let patch = BSplineSurface::create_ruled_surface(&c0, &c1, SurfParamType::V).unwrap();
        let side_face = target
            .add_face_record(Face {
                surface: Some(Surface::from(patch)),
                ..Face::new(shell)
            })
            .unwrap();

        let mut s = FilletSolver::new(1e-6, 0.1, 0.01);
        s.executive = Some(FilletExecutiveRef);
        let side_fg = s
            .create_cliff_roll_over_side_fg(
                &k,
                &target,
                &mut pseudo,
                FilletSolverId(3),
                rail,
                side_edge,
                side_face,
                false,
                0.5,
            )
            .unwrap()
            .unwrap();
        assert_eq!(s.fillet_geoms(), &[side_fg]);
        let g = pseudo.geom(side_fg).unwrap();
        assert_eq!(g.fillet_geom_type(), FilletGeomType::CliffSidePatch);
        assert_eq!(g.rail(0), Some(rail));
        let new_rail = g.rail(1).unwrap();
        assert!(edge::curve(pseudo.brep(), new_rail).unwrap().is_some());
        assert_eq!(pseudo.brep().edge(new_rail).unwrap().edgeuses.len(), 2);
    }

    #[test]
    fn record_fillet_error_in_populates_error_info_and_honours_wr_190() {
        let k = Kernel::default();
        let mut target = Brep::new();
        let v0 = target.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let v1 = target.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
        let te = target
            .add_edge_record(crate::topology::Edge::new([v0, v1]))
            .unwrap();
        let teu = target
            .add_edgeuse_record(Edgeuse {
                edge: Some(te),
                ..Edgeuse::default()
            })
            .unwrap();

        let mut pseudo = FilletBrep::new();
        let geom = FilletGeom::new(&k, None, FilletGeomType::Default).unwrap();
        let g = pseudo.add_geom(geom);
        let r0 = pseudo.make_rail_edge(&k, g, 0).unwrap();
        let r1 = pseudo.make_rail_edge(&k, g, 1).unwrap();
        let mut plane = Plane::from_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        plane.make_nurb().unwrap();
        pseudo
            .geom_mut(g)
            .unwrap()
            .set_fillet_surface(Some(Surface::from(plane)));
        let cl =
            BSplineCurve::create_line_segment(3, Point3::ZERO, Point3::new(1.0, 0.0, 0.0)).unwrap();
        pseudo.geom_mut(g).unwrap().center_line_curve = Some(Curve::from(cl));
        // Only rail 1 has a curve: WR-190 adds rail 0 to the error edges.
        let r1_crv = Curve::from(
            BSplineCurve::create_line_segment(3, Point3::ZERO, Point3::new(0.0, 1.0, 0.0)).unwrap(),
        );
        set_edge_curve(pseudo.brep_mut(), r1, Some(r1_crv)).unwrap();

        let mut s = FilletSolver::new(1e-6, 0.1, 0.01);
        s.edgeuses = [Some(teu), None];
        s.fillet_geoms = vec![g];
        s.status = FilStatus::SurfTracingFailure;

        let mut t = TsectPnt::default();
        *t.crv_pos_mut() = Point3::new(1.25, -2.5, 0.5);

        // Missing executive is rejected before looking at ErrorInfo.
        let mut info = ErrorInfo::default();
        let err = s
            .record_fillet_error_in(
                &target,
                &pseudo,
                FilletErrorType::BadInt,
                &[t.clone()],
                Some("bad int"),
                Some(&mut info),
            )
            .unwrap_err();
        assert!(matches!(err, SolidError::InvalidInput { .. }));

        s.executive = Some(FilletExecutiveRef);
        // Without ErrorInfo, record_fillet_error notes into a scratch record.
        s.record_fillet_error(&target, &pseudo, 5, &[t.clone()], "bad int")
            .unwrap();

        s.record_fillet_error_in(
            &target,
            &pseudo,
            FilletErrorType::BadInt,
            &[t],
            Some("bad int"),
            Some(&mut info),
        )
        .unwrap();
        assert_eq!(info.code, FilletErrorType::BadInt as i32);
        assert_eq!(info.status, FilStatus::SurfTracingFailure as i32);
        assert_eq!(info.edge_type, FilletEdgeType::Unknown as i32);
        assert_eq!(info.edge, Some(SolverErrorObject::FilletedEdge(te)));
        assert_eq!(
            info.surfaces,
            vec![Some(SolverErrorObject::FilletSurface(g))]
        );
        assert_eq!(
            info.curves,
            vec![Some(SolverErrorObject::CenterLineCurve(g))]
        );
        assert_eq!(info.edges, vec![Some(SolverErrorObject::FilletEdge(r0))]);
        assert_eq!(info.location, Some(Point3::new(1.25, -2.5, 0.5)));
        assert_eq!(info.comment, "bad int");
    }

    /// WR-541 (tangency-labs/smlib@bc6ddf9): the corner ball's centre is where the
    /// cylinders' axes meet, also when they are a rounding apart; parallel axes or axes
    /// that miss each other give none.
    #[test]
    fn corner_ball_centre_is_where_the_axes_meet() {
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        // axes along x through (0, 2, 2) and along y through (2, 0, 2 + 1e-9)
        let c = axes_meet(
            Point3::new(0.0, 2.0, 2.0),
            x,
            Point3::new(2.0, 0.0, 2.0 + 1e-9),
            y,
            1e-6,
        )
        .unwrap();
        assert!(
            c.distance(Point3::new(2.0, 2.0, 2.0 + 0.5e-9)) < 1e-15,
            "{c:?}"
        );
        assert!(axes_meet(
            Point3::new(0.0, 0.0, 0.0),
            x,
            Point3::new(0.0, 1.0, 0.0),
            x,
            1e-6
        )
        .is_none());
        assert!(axes_meet(
            Point3::new(0.0, 2.0, 2.0),
            x,
            Point3::new(2.0, 0.0, 3.0),
            y,
            1e-6
        )
        .is_none());
    }

    /// A straight trim whose parameter runs at an uneven rate (the quadratic with u control
    /// points 0, 0.25 and 1 over [0, 1], u(t) = (t + t^2) / 2) runs on to the domain's
    /// boundary u = 1.5 at t = (sqrt(13) - 1) / 2, the root of t^2 + t - 3, not to the chord's
    /// t = 1.5 (where u = 1.875, past the boundary); from its start on the boundary u = 0 it
    /// does not run on.
    #[test]
    fn a_tangent_seam_s_trim_runs_on_to_the_boundary_at_its_own_rate() {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let k = Kernel::default();
        let control = [
            Point3::new(0.0, 0.5, 0.0),
            Point3::new(0.25, 0.5, 0.0),
            Point3::new(1.0, 0.5, 0.0),
        ];
        let trim = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 2,
                degree: 2,
                control_points: &control,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[3, 3],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.5, 1.0);
        let past = trim_runs_on_in(&k, &trim, 1.0, 1.0, &domain).unwrap();
        let exact = (13.0_f64.sqrt() - 1.0) / 2.0;
        assert!((1.0 + past - exact).abs() < 1e-12, "{past}");
        let mut run_on = trim.clone();
        continue_bspline_trim_past_its_ends(&mut run_on);
        let at = run_on.evaluate_point(&k, 1.0 + past).unwrap();
        assert!((at.x - 1.5).abs() < 1e-12, "{at:?}");
        assert_eq!(trim_runs_on_in(&k, &trim, 0.0, -1.0, &domain).unwrap(), 0.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
