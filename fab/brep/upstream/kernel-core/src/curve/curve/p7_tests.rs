
    use super::*;
    use crate::curve::curve::p2::CciGlobalSolver;
    use crate::curve::hermite_curve::HermiteCurve;
    use crate::geom::solution_array::ObjectKind;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Obj(i64);

    impl SolutionObject for Obj {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Other
        }
    }

    fn hermite(p1: [f64; 3], d1: [f64; 3], p2: [f64; 3], d2: [f64; 3]) -> Curve {
        Curve::from(HermiteCurve::new(
            Vec3::from_array(p1),
            Vec3::from_array(d1),
            Vec3::from_array(p2),
            Vec3::from_array(d2),
            3,
        ))
    }

    #[test]
    fn crossing_curves_intersect_once() {
        let k = Kernel::default();
        let a = hermite(
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
        );
        let b = hermite(
            [1.0, -1.0, 0.0],
            [0.0, 2.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 2.0, 0.0],
        );
        let ca = make_curve_cache::<Obj>(&k, &a, Some(Obj(0))).unwrap();
        let cb = make_curve_cache::<Obj>(&k, &b, Some(Obj(1))).unwrap();
        let (ta, tb) = (ca.tree().unwrap(), cb.tree().unwrap());
        let mut gs = CciGlobalSolver::new(
            ta,
            tb,
            a.natural_interval(),
            b.natural_interval(),
            false,
            ProjectionType::Parallel,
        )
        .with_curves(&a, &b, &k);
        let mut sols = SolutionArray::new();
        let req = SolveRequest {
            operation: SolverOperation::Intersect,
            tolerance_3d: 1e-6,
            ..SolveRequest::default()
        };
        // (the Newton intersection reaches SmCCIntersectENFO, unit curve.curve_p5)
        if let Err(e) = gs.solve_it(&req, &mut sols) {
            assert!(e.is_unported());
            return;
        }
        assert_eq!(sols.len(), 1);
        let s = sols.get(0).unwrap();
        assert!((s.start.parameters[0] - 0.5).abs() < 1e-8);
        assert!((s.start.parameters[1] - 0.5).abs() < 1e-8);
        assert_eq!(s.objects[0], Some(Obj(0)));
        assert_eq!(s.objects[1], Some(Obj(1)));
    }

    #[test]
    fn intersection_test_counts_overlapping_spans() {
        let k = Kernel::default();
        let a = hermite(
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
        );
        let b = hermite(
            [1.0, -1.0, 0.0],
            [0.0, 2.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 2.0, 0.0],
        );
        let ca = make_curve_cache::<Obj>(&k, &a, None).unwrap();
        let cb = make_curve_cache::<Obj>(&k, &b, None).unwrap();
        let mut gs = CciGlobalSolver::new(
            ca.tree().unwrap(),
            cb.tree().unwrap(),
            a.natural_interval(),
            b.natural_interval(),
            false,
            ProjectionType::Parallel,
        )
        .with_curves(&a, &b, &k);
        let mut sols = SolutionArray::new();
        let req = SolveRequest {
            operation: SolverOperation::IntersectionTest,
            tolerance_3d: 1e-6,
            ..SolveRequest::default()
        };
        gs.solve_it(&req, &mut sols).unwrap();
        assert_eq!(sols.len(), 1);
        assert!(sols.get(0).unwrap().start.parameters[6] >= 1.0);
    }

    #[test]
    fn far_apart_curves_do_not_intersect() {
        let k = Kernel::default();
        let a = hermite(
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
        );
        let b = hermite(
            [0.0, 5.0, 0.0],
            [2.0, 1.0, 0.0],
            [2.0, 6.0, 0.0],
            [2.0, 0.0, 0.0],
        );
        let ca = make_curve_cache::<Obj>(&k, &a, None).unwrap();
        let cb = make_curve_cache::<Obj>(&k, &b, None).unwrap();
        let mut gs = CciGlobalSolver::new(
            ca.tree().unwrap(),
            cb.tree().unwrap(),
            a.natural_interval(),
            b.natural_interval(),
            false,
            ProjectionType::Parallel,
        )
        .with_curves(&a, &b, &k);
        let mut sols = SolutionArray::new();
        let req = SolveRequest {
            operation: SolverOperation::Intersect,
            tolerance_3d: 1e-6,
            ..SolveRequest::default()
        };
        gs.solve_it(&req, &mut sols).unwrap();
        assert!(sols.is_empty());
    }

    #[test]
    fn solver_without_curves_is_invalid() {
        let k = Kernel::default();
        let a = hermite(
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
        );
        let ca = make_curve_cache::<Obj>(&k, &a, None).unwrap();
        let t = ca.tree().unwrap();
        let mut gs = CciGlobalSolver::new(
            t,
            t,
            a.natural_interval(),
            a.natural_interval(),
            false,
            ProjectionType::Parallel,
        );
        let mut sols = SolutionArray::new();
        let req = SolveRequest {
            operation: SolverOperation::Intersect,
            tolerance_3d: 1e-6,
            ..SolveRequest::default()
        };
        assert!(gs.solve_it(&req, &mut sols).is_err());
    }

    #[test]
    fn a_leaf_without_a_span_is_the_callers_tree() {
        // a cache's tree has a span at every node it builds, so a node without one comes
        // from a tree the caller built
        let tree: Tree<()> = Tree::from_point(Vec3::ZERO, 1.0, false);
        let e = leaf_span(&tree, &TreeNode::new()).unwrap_err();
        assert_eq!(e.curve_failure(), Some(&CurveFailure::CurveNodeWithoutData));
        assert!(!e.is_defect());
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
    }

    #[test]
    fn plane_intersection_and_classification() {
        let k = Kernel::default();
        // a parabola-like arc crossing y = 0.25 twice
        let c = hermite(
            [0.0, 0.0, 0.0],
            [1.0, 2.0, 0.0],
            [2.0, 0.0, 0.0],
            [1.0, -2.0, 0.0],
        );
        let vecs = [Vec3::new(0.0, 1.0, 0.0)];
        let opts = PropertyAnalysisOptions::<Obj> {
            property_value: Some(-0.25),
            opt_vectors: &vecs,
            want_comb: true,
            handle: Some(Obj(0)),
        };
        let ivl = c.natural_interval();
        // (the span solves reach SmCurve::LocalPropertyAnalysis, unit curve.curve_p5)
        match c.global_property_analysis(
            &k,
            &ivl,
            CurvePropertyType::PlaneIntersection,
            1e-6,
            &opts,
        ) {
            Err(e) => assert!(e.is_unported()),
            Ok(r) => {
                assert_eq!(r.solutions.len(), 2);
                for s in r.solutions.as_slice() {
                    let p = c.evaluate_point(&k, s.start.parameters[0]).unwrap();
                    assert!((p.y - 0.25).abs() < 1e-6);
                }
                assert_eq!(r.comb_points.len(), COMB_COUNT);
                assert_eq!(r.comb_vecs.len(), COMB_COUNT);
            }
        }
        match c.global_property_analysis(&k, &ivl, CurvePropertyType::PlaneClassify, 1e-6, &opts) {
            Err(e) => assert!(e.is_unported()),
            Ok(r) => {
                assert_eq!(r.solutions.len(), 1);
                assert_eq!(
                    r.solutions.get(0).unwrap().solution_type,
                    SolutionType::RangeOfValues
                );
            }
        }
    }

    #[test]
    fn perpendicular_to_vector_of_a_line_has_no_solution() {
        let k = Kernel::default();
        let c = hermite(
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
        );
        let vecs = [Vec3::new(0.0, 1.0, 0.0)];
        let opts = PropertyAnalysisOptions::<Obj> {
            opt_vectors: &vecs,
            ..PropertyAnalysisOptions::default()
        };
        let r = c
            .global_property_analysis(
                &k,
                &c.natural_interval(),
                CurvePropertyType::PerpendicularToVector,
                1e-6,
                &opts,
            )
            .unwrap();
        assert!(r.solutions.is_empty());
    }

    #[test]
    fn property_analysis_keeps_the_cache_build_error_as_its_cause() {
        let k = Kernel::default();
        // a B-spline with no NURB: its cache cannot be built
        let c = Curve::from(crate::nurbs::b_spline_curve::BSplineCurve::new(3));
        let built = make_curve_cache::<Obj>(&k, &c, Some(Obj(0))).unwrap_err();
        let opts = PropertyAnalysisOptions::<Obj> {
            property_value: None,
            opt_vectors: &[],
            want_comb: false,
            handle: Some(Obj(0)),
        };
        let e = c
            .global_property_analysis(
                &k,
                &Extent1d::from_raw(0.0, 1.0),
                CurvePropertyType::InflectionPoints,
                1e-6,
                &opts,
            )
            .unwrap_err();
        assert_eq!(e.curve_failure(), Some(&CurveFailure::CacheNotBuilt));
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.cause(), Some(&built));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
