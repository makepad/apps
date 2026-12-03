
    use super::super::p1::tests::{scene, Obj};
    use super::*;
    use crate::math::BIG_DOUBLE;

    #[test]
    fn a_curve_solve_without_its_curve_names_the_missing_edge_curve_or_setup() {
        let kernel = Kernel::default();
        let objects = scene();
        let check = |e: &SolidError, cause: &IntersectFailure| {
            assert_eq!(
                e.upstream_status(),
                Some(crate::error::SM_ERR_NULL_POINTER),
                "{e}"
            );
            assert_eq!(e.intersect_failure(), Some(cause), "{e}");
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e}");
        };
        // through solve_it: a curve/vertex solve whose curve was never set
        let mut solver = TopologySolver::new(
            &kernel,
            &objects,
            SolverOperation::Minimize,
            SolutionRequested::All,
            1e-6,
            BIG_DOUBLE,
            &[],
        );
        let mut local = LocalSolver::new(LocalSolverKind::CurveVertex, false, None);
        let e = local
            .solve_it(&kernel, &mut solver, None, Some(Obj::Vertex(0)))
            .unwrap_err();
        check(&e, &IntersectFailure::NotSetUp);
        // the curve edge has a curve: still not set up
        local.set_curve_edge(Some(Obj::Edge(0)));
        check(
            &local.no_curve(&objects, OP_CV),
            &IntersectFailure::NotSetUp,
        );
        // the curve edge has no curve (the test adapter has none for a non-edge object)
        local.set_curve_edge(Some(Obj::Vertex(0)));
        check(
            &local.no_curve(&objects, OP_CF),
            &IntersectFailure::EdgeWithoutCurve,
        );
    }

    #[test]
    fn nodes_without_object_lists_solve_as_empty_in_both_orders() {
        let kernel = Kernel::default();
        let objects = scene();
        let empty = Tree::<Obj>::from_point(Point3::ZERO, 0.0, false);
        let mut populated = Tree::<Obj>::from_point(Point3::ZERO, 0.0, true);
        let item = populated.object_list().unwrap()[0];
        populated.list_mut(item).unwrap().object = Some(Obj::Vertex(0));
        for swap in [false, true] {
            let mut solver = TopologySolver::new(
                &kernel,
                &objects,
                SolverOperation::Intersect,
                SolutionRequested::All,
                1e-6,
                BIG_DOUBLE,
                &[],
            );
            let mut local = LocalSolver::new(LocalSolverKind::Base, false, None);
            let (first, second) = if swap {
                (&populated, &empty)
            } else {
                (&empty, &populated)
            };
            solver.solve_trees(first, second, &mut local).unwrap();
            assert!(solver.base.solutions.is_empty());
        }
    }
    #[test]
    fn edge_vertex_rejects_the_upstream_wrong_class_operand() {
        let k = &Kernel::default();
        let kernel = Kernel::default();
        let objects = scene();
        for swap in [false, true] {
            let mut solver = TopologySolver::new(
                &kernel,
                &objects,
                SolverOperation::Intersect,
                SolutionRequested::All,
                1e-6,
                BIG_DOUBLE,
                &[],
            );
            let mut local = LocalSolver::new(LocalSolverKind::EdgeVertex, swap, None);
            let curve = Obj::Curve(0, Extent1d::from_min_max(0.0, 10.0));
            let vertex = Obj::Vertex(0);
            let (first, second) = if swap {
                (vertex, curve)
            } else {
                (curve, vertex)
            };
            assert!(matches!(
                local.solve_it(k, &mut solver, Some(first), Some(second)),
                Err(SolidError::InvalidInput { .. })
            ));
            assert!(solver.base.solutions.is_empty());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
