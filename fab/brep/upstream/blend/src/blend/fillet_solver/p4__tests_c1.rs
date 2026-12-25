
    use super::*;
    use crate::blend::fillet_custom_solver::SurfaceId;
    use crate::blend::fillet_geom::p1::{
        FilletGeom, FilletVertex, FilletVertexType, FilletVertexuse,
    };
    use crate::blend::fillet_solver::p1::OffsetSurfaceSlot;
    use crate::curve::line::Line;
    use crate::geom::vector2d::Vec2;
    use crate::intersect::surface_intersector::p1::SrfIndex;
    use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
    use crate::topology::{Edgeuse, Vertexuse};

    /// A solver whose `SetExtensionFlags` is a no-op (the base one needs the
    /// executive).
    struct C1Ops(FilletSolver);

    impl FilletSolverOps for C1Ops {
        fn solver(&self) -> &FilletSolver {
            &self.0
        }
        fn solver_mut(&mut self) -> &mut FilletSolver {
            &mut self.0
        }
        fn set_extension_flags(
            &mut self,
            _k: &Kernel,
            _b: &Brep,
            _corners: &dyn crate::blend::fillet_solver::p1::ExtensionCorners,
        ) -> Result<()> {
            Ok(())
        }
    }

    fn plane(z: f64) -> Surface {
        Surface::from(crate::surface::plane::Plane::new(
            Point3::new(0.0, 0.0, z),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn line_curve(a: [f64; 3], b: [f64; 3], dim: u64) -> Curve {
        Curve::from(Line::from_points(
            Point3::new(a[0], a[1], a[2]),
            Point3::new(b[0], b[1], b[2]),
            dim,
        ))
    }

    /// Target B-rep: one edge (curve `curve`, interval [0,1]) with two edge uses,
    /// each with an open line as UV trim curve.
    fn target(curve: Option<Curve>) -> (Brep, [EdgeuseId; 2]) {
        let mut b = Brep::new();
        let v0 = b.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let v1 = b.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
        let e = b.add_edge(v0, v1).unwrap();
        b.edge_mut(e).unwrap().curve = curve;
        b.edge_mut(e).unwrap().interval = Extent1d::from_min_max(0.0, 1.0);
        let mut eus = Vec::new();
        for o in [OrientType::Same, OrientType::Opposite] {
            let eu = b
                .add_edgeuse_record(Edgeuse {
                    edge: Some(e),
                    orientation: o,
                    uv_trim_curve: Some(line_curve([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 2)),
                    ..Edgeuse::default()
                })
                .unwrap();
            eus.push(eu);
        }
        b.edge_mut(e).unwrap().edgeuses.clone_from(&eus);
        (b, [eus[0], eus[1]])
    }

    /// Pseudo B-rep with geometry 0 whose two rails each have two edge uses, the
    /// vertex types and orientations given per rail edge use, and rail-end points with
    /// noisy UVs (`base + 1e-13`).
    fn fillets(
        k: &Kernel,
        spec: [[(FilletVertexType, OrientType, f64); 2]; 2],
    ) -> (FilletBrep, FilletGeomId, Vec<VertexuseId>) {
        let mut f = FilletBrep::new();
        let mut geom = FilletGeom::new(k, None, FilletGeomType::Default).unwrap();
        let mut vus = Vec::new();
        for (rail_index, rail_spec) in spec.iter().enumerate() {
            let va = f.brep_mut().add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
            let vb = f.brep_mut().add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
            let rail = f.new_fillet_edge(va, vb, None).unwrap();
            let mut eus = Vec::new();
            for (j, (vtype, orient, base)) in rail_spec.iter().enumerate() {
                let v = if j == 0 { va } else { vb };
                let vu = f
                    .brep_mut()
                    .add_vertexuse_record(Vertexuse {
                        vertex: Some(v),
                        ..Vertexuse::default()
                    })
                    .unwrap();
                let eu = f
                    .brep_mut()
                    .add_edgeuse_record(Edgeuse {
                        edge: Some(rail),
                        orientation: *orient,
                        vertexuse: Some(vu),
                        ..Edgeuse::default()
                    })
                    .unwrap();
                eus.push(eu);
                let mut fv = FilletVertex::new(k, None);
                fv.set_fillet_vertex_type(*vtype);
                f.insert_fillet_vertex(v, fv);
                let mut fvu = FilletVertexuse::new();
                *fvu.tsect_pnt_mut().uv_pos_mut(SrfIndex::First) =
                    Point2::new(base + 1.0e-13, base + 0.25);
                *fvu.tsect_pnt_mut().uv_pos_mut(SrfIndex::Second) =
                    Point2::new(base + 0.5 - 1.0e-13, 0.123_456_789);
                f.insert_fillet_vertexuse(vu, fvu);
                vus.push(vu);
            }
            f.brep_mut().edge_mut(rail).unwrap().edgeuses = eus;
            geom.set_rail(rail_index, Some(rail));
        }
        let g = f.add_geom(geom);
        (f, g, vus)
    }

    fn solver(k: &Kernel, eus: [EdgeuseId; 2]) -> C1Ops {
        let mut s = FilletSolver::new(1.0e-5, 0.01, 0.01);
        s.edgeuses = [Some(eus[0]), Some(eus[1])];
        for (i, z) in [(0usize, 0.0), (1, 1.0)] {
            let surface =
                OffsetSurface::new(k, 0.5, plane(z), SurfaceId::Free(i as u32), 0).unwrap();
            s.set_surface(
                i,
                Some(OffsetSurfaceSlot {
                    key: i as u64,
                    surface,
                }),
            )
            .unwrap();
        }
        s.fillet_geoms.push(FilletGeomId(0));
        C1Ops(s)
    }

    const ROWS: [[(FilletVertexType, OrientType, f64); 2]; 2] = [
        [
            (FilletVertexType::Unknown, OrientType::Same, 1.0),
            (FilletVertexType::Mate, OrientType::Opposite, 2.0),
        ],
        [
            (
                FilletVertexType::RailXExtendedEdgeuse,
                OrientType::Same,
                3.0,
            ),
            (FilletVertexType::Unknown, OrientType::Opposite, 4.0),
        ],
    ];

    #[test]
    fn setup_reads_edge_surfaces_and_geometry() {
        let k = Kernel::default();
        let (mut tb, eus) = target(Some(line_curve([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 3)));
        let (mut fb, g, _) = fillets(&k, ROWS);
        let mut ops = solver(&k, eus);
        let mut cx = Cx {
            k: &k,
            target: &mut tb,
            fillets: &mut fb,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let st = c1_setup(&mut ops, &mut cx).unwrap();
        assert_eq!(st.ivl.min(), 0.0);
        assert_eq!(st.ivl.max(), 1.0);
        assert_eq!(st.pv_start[0], Point3::new(0.0, 0.0, 0.0));
        assert_eq!(st.pv_end[0], Point3::new(2.0, 0.0, 0.0));
        assert_eq!(st.geom0, g);
        assert!(!st.split_original_fillet);
        assert!(st.do_sorting);
        assert!(st.tsect_pnts.is_empty());
    }

    #[test]
    fn setup_statuses() {
        let k = Kernel::default();
        let (mut fb, _g, _) = fillets(&k, ROWS);

        // no edge curve: at the edge, SM_ERR_NULL_POINTER
        let (mut tb, eus) = target(None);
        let curveless_edge = tb.edgeuse(eus[0]).unwrap().edge.unwrap();
        let mut ops = solver(&k, eus);
        let mut cx = Cx {
            k: &k,
            target: &mut tb,
            fillets: &mut fb,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let e = c1_setup(&mut ops, &mut cx).unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::EdgeWithoutCurve),
            "{e:?}"
        );
        assert_eq!(
            e.entity(),
            Some(crate::error::EntityRef::Edge(curveless_edge))
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));

        // an edge use of the caller's body without an edge: at the edge use,
        // SM_ERR_NULL_POINTER
        let (mut tb, eus) = target(Some(line_curve([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 3)));
        tb.edgeuse_mut(eus[0]).unwrap().edge = None;
        let (mut edgeless_fb, _, _) = fillets(&k, ROWS);
        let mut edgeless_ops = solver(&k, eus);
        let mut edgeless_cx = Cx {
            k: &k,
            target: &mut tb,
            fillets: &mut edgeless_fb,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let e = c1_setup(&mut edgeless_ops, &mut edgeless_cx).unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::EdgeUseWithoutEdge),
            "{e:?}"
        );
        assert_eq!(e.entity(), Some(crate::error::EntityRef::Edgeuse(eus[0])));
        assert!(!e.is_defect(), "{e:?}");
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));

        // an edge curve not of a B-spline class (a Hermite curve): SM_ERR_NULL_POINTER
        let (mut tb, eus) = target(Some(Curve::from(
            crate::curve::hermite_curve::HermiteCurve::new(
                Point3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Point3::new(2.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                3,
            ),
        )));
        let (mut hermite_fb, _, _) = fillets(&k, ROWS);
        let mut hermite_ops = solver(&k, eus);
        let mut hermite_cx = Cx {
            k: &k,
            target: &mut tb,
            fillets: &mut hermite_fb,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let e = c1_setup(&mut hermite_ops, &mut hermite_cx).unwrap_err();
        assert!(
            matches!(
                e.blend_failure(),
                Some(BlendFailure::Solver(SolverFailure::EdgeCurveNotBSpline {
                    kind,
                    ..
                })) if *kind == "SmHermiteCurve_TYPE"
            ),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));

        // no edge use 0: an upstream NULL dereference
        ops.0.edgeuses = [None, None];
        let e = c1_setup(&mut ops, &mut cx).unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }));

        // the base SetExtensionFlags fails first (no vertex uses, no executive)
        let mut base = solver(&k, eus).0;
        assert!(c1_setup(&mut base, &mut cx).is_err());
    }

    #[test]
    fn rail_ends_skip_mates_order_by_orientation_and_clean_noise() {
        let k = Kernel::default();
        let (mut tb, eus) = target(Some(line_curve([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 3)));
        let (mut fb, _g, vus) = fillets(&k, ROWS);
        let mut ops = solver(&k, eus);
        let mut cx = Cx {
            k: &k,
            target: &mut tb,
            fillets: &mut fb,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let mut st = c1_setup(&mut ops, &mut cx).unwrap();
        let pass = c1_collect_points(&mut ops, &mut cx, &mut st, 0)
            .unwrap()
            .unwrap();
        // rail 0: VU0 (SAME, front); VU1 mate skipped; rail 1: VU2 extended skipped,
        // VU3 (OPPOSITE, back)
        let order: Vec<TsRef> = vec![TsRef::Vertexuse(vus[0]), TsRef::Vertexuse(vus[3])];
        assert_eq!(pass.all, order);
        assert!(st.store.local.is_empty());
        assert!(st.do_sorting);
        // CleanUpNoise written into the vertex uses that were collected
        let p0 = cx.fillets.fillet_vertexuse(vus[0]).unwrap().tsect_pnt();
        assert_eq!(p0.uv_pos(SrfIndex::First), Point2::new(1.0, 1.25));
        assert_eq!(p0.uv_pos(SrfIndex::Second), Point2::new(1.5, 0.123_456_789));
        let p3 = cx.fillets.fillet_vertexuse(vus[3]).unwrap().tsect_pnt();
        assert_eq!(p3.uv_pos(SrfIndex::First), Point2::new(4.0, 4.25));
        // skipped ones untouched
        let p1 = cx.fillets.fillet_vertexuse(vus[1]).unwrap().tsect_pnt();
        assert_eq!(p1.uv_pos(SrfIndex::First).x, 2.0 + 1.0e-13);
    }

    #[test]
    fn same_orientation_inserts_in_front() {
        let k = Kernel::default();
        let rows = [
            [
                (FilletVertexType::Unknown, OrientType::Opposite, 1.0),
                (FilletVertexType::Unknown, OrientType::Same, 2.0),
            ],
            [
                (FilletVertexType::Unknown, OrientType::Same, 3.0),
                (FilletVertexType::Unknown, OrientType::Unknown, 4.0),
            ],
        ];
        let (mut tb, eus) = target(Some(line_curve([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 3)));
        let (mut fb, _g, vus) = fillets(&k, rows);
        let mut ops = solver(&k, eus);
        let mut cx = Cx {
            k: &k,
            target: &mut tb,
            fillets: &mut fb,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let mut st = c1_setup(&mut ops, &mut cx).unwrap();
        let pass = c1_collect_points(&mut ops, &mut cx, &mut st, 1)
            .unwrap()
            .unwrap();
        let v = |i: usize| TsRef::Vertexuse(vus[i]);
        assert_eq!(pass.all, vec![v(2), v(1), v(0), v(3)]);
    }

    #[test]
    fn rail_with_wrong_edgeuse_count_is_sm_err() {
        let k = Kernel::default();
        let (mut tb, eus) = target(Some(line_curve([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 3)));
        let (mut fb, g, _) = fillets(&k, ROWS);
        let rail = fb.geom(g).unwrap().rail(1).unwrap();
        fb.brep_mut().edge_mut(rail).unwrap().edgeuses.pop();
        let mut ops = solver(&k, eus);
        let mut cx = Cx {
            k: &k,
            target: &mut tb,
            fillets: &mut fb,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let mut st = c1_setup(&mut ops, &mut cx).unwrap();
        let e = c1_collect_points(&mut ops, &mut cx, &mut st, 0).unwrap_err();
        assert_eq!(
            e,
            fail(SolverFailure::RailEdgeUseCount {
                fillet_geom: g,
                side: 1,
                count: 1
            })
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// A caller-built fillet geometry reaches the rail checks through the public
    /// `calc_fillet_geom`: a rail with one edge use, or no rail, is the caller's input
    /// (`ErrorKind::InvalidInput`), not a kernel defect.
    #[test]
    fn caller_rail_faults_through_calc_fillet_geom_are_invalid_input() {
        let k = Kernel::default();

        let (mut tb, eus) = target(Some(line_curve([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 3)));
        let (mut fb, g, _) = fillets(&k, ROWS);
        let rail = fb.geom(g).unwrap().rail(1).unwrap();
        fb.brep_mut().edge_mut(rail).unwrap().edgeuses.pop();
        let mut ops = solver(&k, eus);
        let e = FilletSolver::calc_fillet_geom(&mut ops, &k, &mut tb, &mut fb, &[]).unwrap_err();
        assert_eq!(
            e,
            fail(SolverFailure::RailEdgeUseCount {
                fillet_geom: g,
                side: 1,
                count: 1
            })
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert!(!e.is_defect(), "{e:?}");
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));

        let (mut tb, eus) = target(Some(line_curve([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 3)));
        let (mut fb, g, _) = fillets(&k, ROWS);
        fb.geom_mut(g).unwrap().set_rail(1, None);
        let mut ops = solver(&k, eus);
        let e = FilletSolver::calc_fillet_geom(&mut ops, &k, &mut tb, &mut fb, &[]).unwrap_err();
        assert_eq!(
            e,
            fail(SolverFailure::FilletGeomWithoutRail {
                fillet_geom: g,
                side: 1
            })
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert!(!e.is_defect(), "{e:?}");
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
    }

    #[test]
    fn g1_knot_point_error_leaves_the_split_knot() {
        let k = Kernel::default();
        let (mut tb, eus) = target(Some(line_curve([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 3)));
        let (mut fb, g, _) = fillets(&k, ROWS);
        fb.geom_mut(g).unwrap().need_split = true;
        let mut ops = solver(&k, eus);
        let mut cx = Cx {
            k: &k,
            target: &mut tb,
            fillets: &mut fb,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let mut st = c1_setup(&mut ops, &mut cx).unwrap();
        assert!(st.split_original_fillet);
        // split without G1 knots: sIvl.Evaluate(0.5) is pushed, then the knot loop's
        // EvaluateBinormal fails (the edge use is in no loop: SM_ERR_INVALID_INPUT) and
        // returns before RemoveLast
        let e = c1_collect_points(&mut ops, &mut cx, &mut st, 0).unwrap_err();
        assert_eq!(e.operation(), "topology::edgeuse::p3");
        assert_eq!(
            e.upstream_status(),
            Some(crate::error::SM_ERR_INVALID_INPUT)
        );
        assert_eq!(e.entity(), None);
        assert_eq!(ops.0.g1_knots, vec![0.5]);
        assert_eq!(st.split_tsect_pnt, None);
    }

    /// #35160: a G1 knot of the edge's curve at or past an end of the trace's interval (the
    /// curve runs on past the edge's end) is no through point: no cross-section is sought
    /// there, so the collection ends as with no knot. A knot inside is sought (and fails
    /// here, its edge use in no loop).
    #[test]
    fn a_g1_knot_outside_the_trace_interval_is_no_through_point() {
        let k = Kernel::default();
        let run = |knot: Option<f64>| {
            let (mut tb, eus) = target(Some(line_curve([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 3)));
            let (mut fb, _, _) = fillets(&k, ROWS);
            let mut ops = solver(&k, eus);
            let mut cx = Cx {
                k: &k,
                target: &mut tb,
                fillets: &mut fb,
                solvers: GeometrySolvers::Indexed(&[]),
                error_info: None,
            };
            let mut st = c1_setup(&mut ops, &mut cx).unwrap();
            let (low, high) = (st.ivl.min(), st.ivl.max());
            if let Some(knot) = knot {
                ops.0.g1_knots = vec![low + knot * (high - low)];
            }
            c1_collect_points(&mut ops, &mut cx, &mut st, 0).err()
        };
        let none = run(None);
        let inside = run(Some(0.5)).unwrap();
        assert_eq!(inside.operation(), "topology::edgeuse::p3");
        assert_ne!(none.as_ref(), Some(&inside));
        for knot in [0.0, 1.0, -0.5, 1.5] {
            assert_eq!(run(Some(knot)), none, "knot at {knot} of the interval");
        }
    }

    /// A closed degree-1 B-spline triangle over [0,1] in the UV plane.
    fn closed_uv_curve() -> Curve {
        use crate::nurbs::math::CPoint;
        let pw = [
            CPoint::new(0.0, 0.0, 0.0, 1.0),
            CPoint::new(1.0, 0.0, 0.0, 1.0),
            CPoint::new(1.0, 1.0, 0.0, 1.0),
            CPoint::new(0.0, 0.0, 0.0, 1.0),
        ];
        let u = [0.0, 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 1.0];
        Curve::from(BSplineCurve::from_data(2, 3, 5, 1, &pw, &u).unwrap())
    }

    #[test]
    fn closed_trim_curves() {
        let k = Kernel::default();
        let (mut tb, eus) = target(Some(line_curve([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 3)));
        for eu in eus {
            tb.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(closed_uv_curve());
        }
        let (mut fb, _g, vus) = fillets(&k, ROWS);
        let mut ops = solver(&k, eus);
        let mut cx = Cx {
            k: &k,
            target: &mut tb,
            fillets: &mut fb,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let mut st = c1_setup(&mut ops, &mut cx).unwrap();
        // pass 0 closed: continue (nothing collected, nothing cleaned)
        assert!(c1_collect_points(&mut ops, &mut cx, &mut st, 0)
            .unwrap()
            .is_none());
        assert!(st.do_sorting);
        let p0 = cx.fillets.fillet_vertexuse(vus[0]).unwrap().tsect_pnt();
        assert_eq!(p0.uv_pos(SrfIndex::First).x, 1.0 + 1.0e-13);
        // pass 1 closed: no sorting, collection goes on
        let pass = c1_collect_points(&mut ops, &mut cx, &mut st, 1)
            .unwrap()
            .unwrap();
        assert!(!st.do_sorting);
        assert_eq!(pass.all.len(), 2);
    }

    #[test]
    fn missing_trim_curve_creation_status_is_returned() {
        let k = Kernel::default();
        let (mut tb, eus) = target(Some(line_curve([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 3)));
        for eu in eus {
            tb.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
        }
        let (mut fb, _g, _) = fillets(&k, ROWS);
        let mut ops = solver(&k, eus);
        let mut cx = Cx {
            k: &k,
            target: &mut tb,
            fillets: &mut fb,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let mut st = c1_setup(&mut ops, &mut cx).unwrap();
        // GetOrCreateUVTrimCurve builds the missing curve; CreateUVTrimCurve's failing
        // status (here NER) is SER'd
        let e = c1_collect_points(&mut ops, &mut cx, &mut st, 0).unwrap_err();
        assert_eq!(e.operation(), "topology::edgeuse::p3");
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        assert_eq!(e.entity(), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
