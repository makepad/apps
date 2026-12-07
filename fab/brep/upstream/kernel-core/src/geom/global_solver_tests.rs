
    use super::*;
    use crate::geom::extent1d::Extent1d;
    use crate::geom::solution_array::ObjectKind;
    use crate::geom::tree::TreeNode;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Obj;

    impl SolutionObject for Obj {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Other
        }
    }

    fn leaf(min: [f64; 3], max: [f64; 3]) -> TreeNode<Obj> {
        let mut n = TreeNode::new();
        n.bbox = Extent3d::from_points(Vec3::from_array(min), Vec3::from_array(max));
        n
    }

    /// A two-level tree: a top box over [x0, x0+2] split in two along x.
    fn split_tree(x0: f64) -> Tree<Obj> {
        let mut t = Tree::new(None);
        let top = t.add_node(leaf([x0, 0.0, 0.0], [x0 + 2.0, 1.0, 1.0]));
        let c1 = t.add_node(leaf([x0, 0.0, 0.0], [x0 + 1.0, 1.0, 1.0]));
        let c2 = t.add_node(leaf([x0 + 1.0, 0.0, 0.0], [x0 + 2.0, 1.0, 1.0]));
        if let Ok(n) = t.node_mut(top) {
            n.child1 = Some(c1);
            n.child2 = Some(c2);
        }
        for c in [c1, c2] {
            if let Ok(n) = t.node_mut(c) {
                n.parent = Some(top);
            }
        }
        t.set_top_node(Some(top));
        t
    }

    fn single(value: f64, p0: f64) -> Solution<Obj> {
        let mut s = Solution::new();
        s.solution_type = SolutionType::SingleValue;
        s.num_variables = 1;
        s.start.solution_value = value;
        s.start.parameters[0] = p0;
        s
    }

    fn range(v0: f64, p0: f64, v1: f64, p1: f64) -> Solution<Obj> {
        let mut s = single(v0, p0);
        s.solution_type = SolutionType::RangeOfValues;
        s.end.solution_value = v1;
        s.end.parameters[0] = p1;
        s
    }

    #[test]
    fn projected_extrema_bounds_share_objective_units() {
        fn may(normal: Vec3, op: SolverOperation, incumbent: f64, tol: f64) -> bool {
            let mut first = Tree::new(None);
            let ia = first.add_node(leaf([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]));
            first.set_top_node(Some(ia));
            let mut second = Tree::new(None);
            // The branch is the segment x in [2,4], at y=0,z=7. Its sphere
            // has center (3,0,7), radius 1; these projected bounds are exact.
            let ib = second.add_node(leaf([2.0, 0.0, 7.0], [4.0, 0.0, 7.0]));
            second.set_top_node(Some(ib));
            let mut solver = GlobalSolver::with_trees(&first, &second, 0);
            solver.operation = op;
            solver.opt_vectors = vec![normal];
            solver.best_answer_so_far_sq = incumbent * incumbent;
            solver.tolerance_3d = tol;
            solver
                .branch_may_contain_answers(&[Some(ia), Some(ib), None])
                .unwrap()
        }
        for normal_scale in [0.5, 1.0, 2.0, -2.0] {
            let normal = Vec3::Z * normal_scale;
            let q = normal_scale * normal_scale;
            let min = SolverOperation::ProjectedMinimize;
            let max = SolverOperation::ProjectedMaximize;
            // Actual minimum=2q, maximum=4q. Retain every improving branch,
            // and exclude a branch whose best possible value is worse.
            assert!(may(normal, min, 2.5 * q, 0.0));
            assert!(!may(normal, min, 1.5 * q, 0.0));
            assert!(may(normal, max, 3.5 * q, 0.0));
            assert!(!may(normal, max, 4.5 * q, 0.0));
            // Tolerance belongs to the reported objective, not physical space.
            assert!(may(normal, min, 2.0 * q - 0.0625, 0.125));
            assert!(!may(normal, min, 2.0 * q - 0.25, 0.125));
            assert!(may(normal, max, 4.0 * q + 0.0625, 0.125));
            assert!(!may(normal, max, 4.0 * q + 0.25, 0.125));
        }
        for normal in [Vec3::ZERO, Vec3::new(f64::INFINITY, 0.0, 0.0)] {
            for op in [
                SolverOperation::ProjectedMinimize,
                SolverOperation::ProjectedMaximize,
            ] {
                assert!(may(normal, op, 1.0, 0.0));
            }
        }
    }

    #[test]
    fn perspective_culling_uses_each_spheres_own_radius_and_center() {
        fn may(a: ([f64; 3], [f64; 3]), b: ([f64; 3], [f64; 3])) -> bool {
            let mut first = Tree::new(None);
            let ia = first.add_node(leaf(a.0, a.1));
            first.set_top_node(Some(ia));
            let mut second = Tree::new(None);
            let ib = second.add_node(leaf(b.0, b.1));
            second.set_top_node(Some(ib));
            let mut solver = GlobalSolver::with_trees(&first, &second, 0);
            solver.operation = SolverOperation::PerspectiveIntersect;
            solver.opt_vectors = vec![
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::ZERO,
            ];
            solver
                .branch_may_contain_answers(&[Some(ia), Some(ib), None])
                .unwrap()
        }
        let point = ([1.75, 0.0, 2.0], [1.75, 0.0, 2.0]);
        let separate = ([3.0, 0.0, 2.0], [3.0, 0.0, 2.0]);
        // Distinct point projections at x=.875 and x=1.5 have zero radii.
        assert!(!may(point, separate));
        assert!(!may(separate, point));
        let contains = ([0.0, 0.0, 2.0], [2.0, 0.0, 2.0]);
        // The second box actually contains the first point; using the first
        // sphere's zero radius must not shrink away this intersection.
        assert!(may(point, contains));
        assert!(may(contains, point));
        assert!(may(point, point));
    }

    #[test]
    fn codes_round_trip() {
        for op in SolverOperation::ALL {
            assert_eq!(SolverOperation::from_code(op.code()), Some(op));
        }
        assert_eq!(SolverOperation::ProjectedTangentThroughPoint.code(), 24);
        assert_eq!(SolutionRequested::Nodes.code(), 3);
        assert_eq!(OperationCategory::Other.code(), 3);
        assert_eq!(SolutionPairType::DiffParameters.code(), 3);
    }

    #[test]
    fn solve_depth_is_restored_after_a_recursive_error() {
        struct Repeating {
            base: GlobalSolver<'static, Obj>,
            stop: bool,
        }
        impl GlobalSolve<'static, Obj> for Repeating {
            fn solver(&self) -> &GlobalSolver<'static, Obj> {
                &self.base
            }

            fn solver_mut(&mut self) -> &mut GlobalSolver<'static, Obj> {
                &mut self.base
            }

            fn branch_may_contain_answers(&mut self, _: &Branch) -> Result<bool> {
                Ok(!self.stop)
            }

            fn are_ready_for_local_solve(&self, _: &Branch) -> Result<bool> {
                Ok(false)
            }

            fn subdivide(&mut self, branch: &Branch) -> Result<(Branch, Branch)> {
                Ok((*branch, *branch))
            }
        }

        let mut solver = Repeating {
            base: GlobalSolver::new(),
            stop: false,
        };
        // Exercise the last two recursion levels without filling the test
        // thread's stack. A cyclic branch must return an error and unwind both.
        solver.base.solve_depth = MAX_SOLVE_DEPTH - 1;
        let branch = [None; MAX_SOLVER_TREES];
        assert!(matches!(
            solver.solve_branch(&branch),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(solver.base.solve_depth, MAX_SOLVE_DEPTH - 1);

        // The same solver remains usable after the error.
        solver.base.solve_depth = 0;
        solver.stop = true;
        solver.solve_branch(&branch).unwrap();
        assert_eq!(solver.base.solve_depth, 0);
    }

    #[test]
    fn intersect_collects_overlapping_leaf_pairs() {
        let a = split_tree(0.0);
        let b = split_tree(1.5);
        let mut solver = GlobalSolver::with_trees(&a, &b, 0);
        let mut sols = SolutionArray::new();
        solver
            .solve_it(
                &SolveRequest {
                    operation: SolverOperation::Intersect,
                    best_answer_so_far_sq: 0.0,
                    ..SolveRequest::default()
                },
                &mut sols,
            )
            .unwrap();
        // a = [0,1],[1,2]; b = [1.5,2.5],[2.5,3.5]: only a.c2 meets b.c1
        assert_eq!(sols.len(), 1);
        let s = sols.get(0).unwrap();
        assert_eq!(s.solution_type, SolutionType::NodesOnly);
        assert_eq!(s.nodes[0], Some(NodeId(2)));
        assert_eq!(s.nodes[1], Some(NodeId(1)));
        assert_eq!(solver.category, OperationCategory::Other);
        assert!(!solver.projected_operation);
    }

    #[test]
    fn maximize_resets_big_best_answer() {
        let a = split_tree(0.0);
        let b = split_tree(5.0);
        let mut solver = GlobalSolver::with_trees(&a, &b, 0);
        let mut sols = SolutionArray::new();
        solver
            .solve_it(
                &SolveRequest {
                    operation: SolverOperation::Maximize,
                    best_answer_so_far_sq: BIG_DOUBLE,
                    ..SolveRequest::default()
                },
                &mut sols,
            )
            .unwrap();
        assert_eq!(solver.best_answer_so_far_sq, 0.0);
        assert_eq!(sols.len(), 4);
        // maximize visits the far child first
        assert_eq!(sols.get(0).unwrap().nodes[0], Some(NodeId(1)));
    }

    #[test]
    fn missing_top_node_is_an_error() {
        let a: Tree<Obj> = Tree::new(None);
        let mut solver = GlobalSolver::with_tree(&a, 0);
        let mut sols = SolutionArray::new();
        assert!(solver
            .solve_it(
                &SolveRequest {
                    operation: SolverOperation::Find,
                    best_answer_so_far_sq: 0.0,
                    ..SolveRequest::default()
                },
                &mut sols,
            )
            .is_err());
    }

    /// Fuzz regression: a child link back to the top node made `SolveBranch`
    /// recurse until the stack overflowed; now the solve is refused up front.
    #[test]
    fn cyclic_or_too_deep_trees_are_errors() {
        let request = SolveRequest {
            operation: SolverOperation::Intersect,
            ..SolveRequest::default()
        };
        let mut cyclic = split_tree(0.0);
        if let Ok(n) = cyclic.node_mut(NodeId(1)) {
            n.child1 = Some(NodeId(0));
            n.child2 = Some(NodeId(2));
        }
        let mut solver = GlobalSolver::with_tree(&cyclic, 0);
        let mut sols = SolutionArray::new();
        assert!(matches!(
            solver.solve_it(&request, &mut sols),
            Err(SolidError::InvalidInput { .. })
        ));

        // a chain of MAX_SOLVE_DEPTH + 1 levels (shared leaf siblings)
        let mut deep = Tree::new(None);
        let leaf_id = deep.add_node(leaf([0.0; 3], [1.0; 3]));
        let mut below = leaf_id;
        for _ in 0..=MAX_SOLVE_DEPTH {
            let mut n = leaf([0.0; 3], [1.0; 3]);
            n.child1 = Some(below);
            n.child2 = Some(leaf_id);
            below = deep.add_node(n);
        }
        deep.set_top_node(Some(below));
        let mut solver = GlobalSolver::with_tree(&deep, 0);
        assert!(matches!(
            solver.solve_it(&request, &mut sols),
            Err(SolidError::InvalidInput { .. })
        ));

        // the ordinary two-level tree passes the check
        let ok = split_tree(0.0);
        let solver = GlobalSolver::with_tree(&ok, 0);
        assert!(solver
            .check_solve_depth(&[ok.top_node(), None, None])
            .is_ok());
    }

    #[test]
    fn add_sorted_solution_sorts_and_absorbs_points() {
        let mut solver: GlobalSolver<'_, Obj> = GlobalSolver::new();
        solver.set_solver_operation(SolverOperation::Find);
        solver.set_3d_tolerance(1e-6);
        solver
            .add_sorted_solution(&single(0.0, 3.0), SortKey::ByFirstParameter, true)
            .unwrap();
        solver
            .add_sorted_solution(&single(0.0, 1.0), SortKey::ByFirstParameter, true)
            .unwrap();
        assert_eq!(solver.solutions.len(), 2);
        assert_eq!(solver.solutions.get(0).unwrap().start.parameters[0], 1.0);
        // a range over both points absorbs them
        solver
            .add_sorted_solution(&range(0.0, 0.5, 0.0, 4.0), SortKey::ByFirstParameter, true)
            .unwrap();
        assert_eq!(solver.solutions.len(), 1);
        assert_eq!(
            solver.solutions.get(0).unwrap().solution_type,
            SolutionType::RangeOfValues
        );
        // duplicates and BIG_DOUBLE solutions are skipped
        solver
            .add_sorted_solution(&single(BIG_DOUBLE, 9.0), SortKey::ByFirstParameter, true)
            .unwrap();
        assert_eq!(solver.solutions.len(), 1);
    }

    #[test]
    fn intersect_point_splits_range() {
        let mut solver: GlobalSolver<'_, Obj> = GlobalSolver::new();
        solver.set_3d_tolerance(1e-6);
        solver
            .add_sorted_solution(
                &range(1e-3, 0.0, 1e-3, 2.0),
                SortKey::ByFirstParameter,
                true,
            )
            .unwrap();
        solver
            .add_sorted_solution(&single(1e-9, 1.0), SortKey::ByFirstParameter, true)
            .unwrap();
        assert_eq!(solver.solutions.len(), 2);
        let a = solver.solutions.get(0).unwrap();
        let b = solver.solutions.get(1).unwrap();
        assert_eq!(a.end.parameters[0], 1.0);
        assert_eq!(b.solution_type, SolutionType::RangeOfValues);
        assert_eq!(b.end.parameters[0], 2.0);
    }

    /// The range a tight point is turned into, when it splits a range, is a stretch,
    /// not the point's contact, and the range it splits is cut at a point it did not
    /// type: both are unclassified when the two were, and undecided once either was
    /// typed.
    #[test]
    fn a_range_made_from_a_point_is_unclassified() {
        for (range_contact, point_contact, want) in [
            (
                Contact::Unclassified,
                Contact::Unclassified,
                Contact::Unclassified,
            ),
            (Contact::Touching, Contact::Crossing, Contact::Undecided),
            (Contact::Unclassified, Contact::Crossing, Contact::Undecided),
        ] {
            let mut solver: GlobalSolver<'_, Obj> = GlobalSolver::new();
            solver.set_3d_tolerance(1e-6);
            let mut whole = range(1e-3, 0.0, 1e-3, 2.0);
            whole.contact = range_contact;
            solver
                .add_sorted_solution(&whole, SortKey::ByFirstParameter, true)
                .unwrap();
            let mut point = single(1e-9, 1.0);
            point.contact = point_contact;
            solver
                .add_sorted_solution(&point, SortKey::ByFirstParameter, true)
                .unwrap();
            assert_eq!(solver.solutions.len(), 2);
            let a = solver.solutions.get(0).unwrap();
            let b = solver.solutions.get(1).unwrap();
            assert_eq!((a.end.parameters[0], a.contact), (1.0, want));
            assert_eq!(b.solution_type, SolutionType::RangeOfValues);
            assert_eq!(b.contact, want);
        }
    }

    /// A limit root (`Solution::limit_root`) the solver's combination takes in leaves its
    /// mark on what it makes: a range absorbing a point, a range taking in a range, and both
    /// ranges a tight point splits a range into; a point that is no limit root leaves none.
    #[test]
    fn a_combination_keeps_a_limit_root_mark() {
        for marked in [true, false] {
            let mark = |mut s: Solution<Obj>, on: bool| {
                s.limit_root = on;
                s
            };
            // a loose point inside a range, absorbed; a range inside a range
            for inner in [single(1e-3, 1.0), range(0.0, 0.5, 0.0, 1.5)] {
                let mut solver: GlobalSolver<'_, Obj> = GlobalSolver::new();
                solver.set_solver_operation(SolverOperation::Find);
                solver.set_3d_tolerance(1e-6);
                for s in [range(0.0, 0.0, 0.0, 2.0), mark(inner, marked)] {
                    solver
                        .add_sorted_solution(&s, SortKey::ByFirstParameter, true)
                        .unwrap();
                }
                assert_eq!(solver.solutions.len(), 1);
                assert_eq!(solver.solutions.get(0).unwrap().limit_root, marked);
            }
            // a tight point splitting a range: both ranges carry the mark
            let mut solver: GlobalSolver<'_, Obj> = GlobalSolver::new();
            solver.set_3d_tolerance(1e-6);
            for s in [range(1e-3, 0.0, 1e-3, 2.0), mark(single(1e-9, 1.0), marked)] {
                solver
                    .add_sorted_solution(&s, SortKey::ByFirstParameter, true)
                    .unwrap();
            }
            assert_eq!(solver.solutions.len(), 2);
            for s in solver.solutions.as_slice() {
                assert_eq!(s.limit_root, marked);
            }
        }
    }

    /// A duplicate `add_sorted_solution` drops leaves the solution it keeps with the
    /// merged contact of both, whichever of the two it keeps.
    #[test]
    fn a_dropped_duplicate_merges_its_contact_into_the_kept_one() {
        for (stored, added, want) in [
            (Contact::Crossing, Contact::Touching, Contact::Undecided),
            (Contact::Crossing, Contact::Crossing, Contact::Undecided),
            (Contact::Unclassified, Contact::Touching, Contact::Undecided),
            (
                Contact::Unclassified,
                Contact::Unclassified,
                Contact::Unclassified,
            ),
            (Contact::Undecided, Contact::Crossing, Contact::Undecided),
        ] {
            // the added one is tighter (kept), then looser (dropped)
            for (v_stored, v_added) in [(2e-7, 1e-7), (1e-7, 2e-7)] {
                let mut solver: GlobalSolver<'_, Obj> = GlobalSolver::new();
                solver.set_solver_operation(SolverOperation::Find);
                solver.set_3d_tolerance(1e-6);
                let mut first = single(v_stored, 1.0);
                first.contact = stored;
                let mut second = single(v_added, 1.0);
                second.contact = added;
                for s in [first, second] {
                    solver
                        .add_sorted_solution(&s, SortKey::ByFirstParameter, true)
                        .unwrap();
                }
                assert_eq!(solver.solutions.len(), 1);
                let kept = solver.solutions.get(0).unwrap();
                assert_eq!(kept.start.solution_value, 1e-7, "{stored:?} {added:?}");
                assert_eq!(kept.contact, want, "{stored:?} {added:?} {v_stored}");
                // the same with a unique box on either one or both: the solution kept is no
                // crossing, so it keeps no box
                let boxed = Some([[0.5, 1.5], [0.0, 1.0]]);
                for (box_first, box_second) in [(true, false), (false, true), (true, true)] {
                    let mut solver: GlobalSolver<'_, Obj> = GlobalSolver::new();
                    solver.set_solver_operation(SolverOperation::Find);
                    solver.set_3d_tolerance(1e-6);
                    let (mut a, mut b) = (first, second);
                    if box_first {
                        a.unique = boxed;
                    }
                    if box_second {
                        b.unique = boxed;
                    }
                    for s in [a, b] {
                        solver
                            .add_sorted_solution(&s, SortKey::ByFirstParameter, true)
                            .unwrap();
                    }
                    assert_eq!(solver.solutions.len(), 1);
                    let kept = solver.solutions.get(0).unwrap();
                    assert_eq!(
                        (kept.contact, kept.unique),
                        (want, None),
                        "{stored:?} {added:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn minimize_keeps_best_within_tolerance() {
        let mut solver: GlobalSolver<'_, Obj> = GlobalSolver::new();
        solver.set_solver_operation(SolverOperation::Minimize);
        solver.set_best_answer_so_far_sq(BIG_DOUBLE);
        solver.set_3d_tolerance(0.1);
        for (v, p) in [(1.0, 0.0), (0.5, 1.0), (0.55, 2.0), (3.0, 3.0)] {
            solver
                .add_sorted_solution(&single(v, p), SortKey::BySolutionValue, true)
                .unwrap();
        }
        let values: Vec<f64> = solver
            .solutions
            .as_slice()
            .iter()
            .map(|s| s.start.solution_value)
            .collect();
        assert_eq!(values, vec![0.5, 0.55]);
        assert_eq!(solver.best_answer_so_far_sq, 0.25);
    }

    #[test]
    fn identical_solutions_prefers_tighter() {
        let solver: GlobalSolver<'_, Obj> = GlobalSolver::new();
        let (pair, pref) = solver
            .identical_solutions(&single(2e-7, 1.0), &single(1e-7, 1.0))
            .unwrap();
        assert_eq!(pair, SolutionPairType::Identical);
        assert_eq!(pref, Some(PreferredSolution::Second));
        let (pair, _) = solver
            .identical_solutions(&single(0.0, 1.0), &single(0.0, 1.1))
            .unwrap();
        assert_eq!(pair, SolutionPairType::DiffParameters);
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct UnitCurve;

    impl SolutionObject for UnitCurve {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Curve
        }

        fn natural_interval(&self) -> Option<Extent1d> {
            Some(Extent1d::from_min_max(0.0, 1.0))
        }
    }

    fn curve_single(value: f64, t: f64) -> Solution<UnitCurve> {
        let mut s = Solution::new();
        s.solution_type = SolutionType::SingleValue;
        s.num_objects = 1;
        s.objects[0] = Some(UnitCurve);
        s.num_variables = 1;
        s.start.solution_value = value;
        s.start.parameters[0] = t;
        s
    }

    fn curve_leaf(min: [f64; 3], max: [f64; 3]) -> TreeNode<UnitCurve> {
        let mut n = TreeNode::new();
        n.bbox = Extent3d::from_points(Vec3::from_array(min), Vec3::from_array(max));
        n
    }

    #[test]
    fn wr21_identical_solutions_maximize_prefers_larger() {
        let sol_hi = curve_single(0.42578125, 0.50001);
        let sol_lo = curve_single(0.425781245, 0.5);

        for op in [
            SolverOperation::Maximize,
            SolverOperation::DirectedMaximize,
            SolverOperation::ProjectedMaximize,
        ] {
            let k = Kernel::default();
            let mut solver_fixed: GlobalSolver<'_, UnitCurve> = GlobalSolver::new_with_kernel(&k);
            solver_fixed.set_solver_operation(op);

            // WR-21: prefers `>` (larger value `sol_hi`) in both argument orders.
            assert_eq!(
                solver_fixed.identical_solutions(&sol_hi, &sol_lo).unwrap(),
                (SolutionPairType::Identical, Some(PreferredSolution::First)),
            );
            assert_eq!(
                solver_fixed.identical_solutions(&sol_lo, &sol_hi).unwrap(),
                (SolutionPairType::Identical, Some(PreferredSolution::Second)),
            );

            // Exact value ties prefer `Second` (retaining an existing stored solution).
            let sol_tie = curve_single(0.42578125, 0.50002);
            assert_eq!(
                solver_fixed.identical_solutions(&sol_hi, &sol_tie).unwrap(),
                (SolutionPairType::Identical, Some(PreferredSolution::Second)),
            );

            // Solutions separated by more than `EFF_ZERO_SQRT` remain distinct (`DiffCounts`).
            let sol_far_val = curve_single(0.42578125 - 2.0 * EFF_ZERO_SQRT, 0.50001);
            assert_eq!(
                solver_fixed
                    .identical_solutions(&sol_hi, &sol_far_val)
                    .unwrap(),
                (SolutionPairType::DiffCounts, None),
            );
        }
    }

    #[test]
    fn wr21_add_sorted_solution_keeps_true_interior_maximum() {
        struct TwoLeafMaxSolver<'t> {
            base: GlobalSolver<'t, UnitCurve>,
            leaf_solutions: [(NodeId, Solution<UnitCurve>); 2],
        }

        impl<'t> GlobalSolve<'t, UnitCurve> for TwoLeafMaxSolver<'t> {
            fn solver(&self) -> &GlobalSolver<'t, UnitCurve> {
                &self.base
            }

            fn solver_mut(&mut self) -> &mut GlobalSolver<'t, UnitCurve> {
                &mut self.base
            }

            fn local_solve(&mut self, branch: &Branch) -> Result<bool> {
                let leaf_id = branch[1].unwrap();
                let leaf_solutions = self.leaf_solutions;
                for (id, sol) in &leaf_solutions {
                    if *id == leaf_id {
                        self.add_sorted_solution(sol, SortKey::BySolutionValue, true)?;
                    }
                }
                Ok(false)
            }
        }

        let sol_interior = curve_single(0.42578125, 0.50001);
        let sol_boundary = curve_single(0.425781242, 0.5);

        // Direct `add_sorted_solution` in both arrival orders.
        for candidates in [[sol_interior, sol_boundary], [sol_boundary, sol_interior]] {
            let k = Kernel::default();
            let mut solver: GlobalSolver<'_, UnitCurve> = GlobalSolver::new_with_kernel(&k);
            solver.set_solver_operation(SolverOperation::Maximize);
            solver.set_operation_category(OperationCategory::Maximize);
            solver.set_solution_requested(SolutionRequested::All);
            solver.set_3d_tolerance(1.0e-5);
            solver.set_best_answer_so_far_sq(0.0);

            for c in &candidates {
                solver
                    .add_sorted_solution(c, SortKey::BySolutionValue, true)
                    .unwrap();
            }

            assert_eq!(solver.solutions.len(), 1);
            let kept = solver.solutions.get(0).unwrap();
            assert_eq!(kept.start.solution_value, 0.42578125);
            assert_eq!(kept.start.parameters[0], 0.50001);
            assert_eq!(solver.best_answer_so_far_sq, 0.42578125 * 0.42578125);
        }

        // Full two-tree `solve_it` across two adjacent curve-span leaves in both leaf assignments.
        let mut pt_tree = Tree::new(None);
        let pt_top = pt_tree.add_node(curve_leaf([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]));
        pt_tree.set_top_node(Some(pt_top));

        let mut crv_tree = Tree::new(None);
        let top = crv_tree.add_node(curve_leaf([0.0, 0.0, 0.0], [1.0, 1.0, 0.0]));
        let c1 = crv_tree.add_node(curve_leaf([0.0, 0.0, 0.0], [0.5, 1.0, 0.0]));
        let c2 = crv_tree.add_node(curve_leaf([0.5, 0.0, 0.0], [1.0, 1.0, 0.0]));
        if let Ok(n) = crv_tree.node_mut(top) {
            n.child1 = Some(c1);
            n.child2 = Some(c2);
        }
        for c in [c1, c2] {
            if let Ok(n) = crv_tree.node_mut(c) {
                n.parent = Some(top);
            }
        }
        crv_tree.set_top_node(Some(top));

        for leaf_solutions in [
            [(c1, sol_boundary), (c2, sol_interior)],
            [(c1, sol_interior), (c2, sol_boundary)],
        ] {
            let k = Kernel::default();
            let mut solver = TwoLeafMaxSolver {
                base: GlobalSolver::with_trees_and_kernel(&k, &pt_tree, &crv_tree, 1),
                leaf_solutions,
            };
            let mut out = SolutionArray::new();
            solver
                .solve_it(
                    &SolveRequest {
                        operation: SolverOperation::Maximize,
                        solution_requested: SolutionRequested::All,
                        tolerance_3d: 1.0e-5,
                        best_answer_so_far_sq: BIG_DOUBLE,
                        opt_vectors: &[],
                    },
                    &mut out,
                )
                .unwrap();

            assert_eq!(out.len(), 1);
            let kept = out.get(0).unwrap();
            assert_eq!(kept.start.solution_value, 0.42578125);
            assert_eq!(kept.start.parameters[0], 0.50001);
        }
    }

    #[test]
    fn wr21_minimize_and_intersect_unchanged() {
        let k = Kernel::default();

        let mut one_tree = Tree::new(None);
        let top = one_tree.add_node(curve_leaf([0.0, 0.0, 0.0], [1.0, 1.0, 0.0]));
        one_tree.set_top_node(Some(top));
        let mut solver = GlobalSolver::with_tree_and_kernel(&k, &one_tree, 1);

        let sol_hi = curve_single(2.0e-7, 0.50001);
        let sol_lo = curve_single(1.0e-7, 0.5);

        for op in [
            SolverOperation::Minimize,
            SolverOperation::DirectedMinimize,
            SolverOperation::ProjectedMinimize,
            SolverOperation::Intersect,
            SolverOperation::AtDistance,
            SolverOperation::Rayfire,
            SolverOperation::Normalize,
            SolverOperation::Find,
            SolverOperation::Signed3dDirectedMinimize,
            SolverOperation::Signed3dDirectedMaximize,
            SolverOperation::SignedDirectedMinimize,
            SolverOperation::SignedAngleMinimize,
            SolverOperation::SignedPivotMinimize,
        ] {
            solver.set_solver_operation(op);
            assert_eq!(
                solver.identical_solutions(&sol_hi, &sol_lo).unwrap(),
                (SolutionPairType::Identical, Some(PreferredSolution::Second)),
            );
            assert_eq!(
                solver.identical_solutions(&sol_lo, &sol_hi).unwrap(),
                (SolutionPairType::Identical, Some(PreferredSolution::First)),
            );
        }
    }

    #[test]
    fn optional_proof_validation_prices_shared_dag_storage_before_arrays() {
        let mut tree = split_tree(0.0);
        let root = tree.top_node().unwrap();
        let child = tree.node(root).unwrap().child1.unwrap();
        tree.node_mut(root).unwrap().child2 = Some(child);
        let before = subtree_height(&tree, root, "test DAG", None).unwrap();
        let ample = ProofWork::new(16_000);
        assert_eq!(
            subtree_height(&tree, root, "test DAG", Some(&ample)).unwrap(),
            before
        );
        let short = ProofWork::new(100);
        assert!(matches!(
            subtree_height(&tree, root, "test DAG", Some(&short)),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert!(short.is_disabled());
        assert_eq!(
            subtree_height(&tree, root, "test DAG", None).unwrap(),
            before
        );
    }

    #[test]
    fn optional_proof_branches_spend_shared_work_without_counter_resets() {
        struct Repeated {
            base: GlobalSolver<'static, Obj>,
        }
        impl GlobalSolve<'static, Obj> for Repeated {
            fn solver(&self) -> &GlobalSolver<'static, Obj> {
                &self.base
            }
            fn solver_mut(&mut self) -> &mut GlobalSolver<'static, Obj> {
                &mut self.base
            }
            fn branch_may_contain_answers(&mut self, _: &Branch) -> Result<bool> {
                Ok(true)
            }
            fn are_ready_for_local_solve(&self, _: &Branch) -> Result<bool> {
                Ok(false)
            }
            fn subdivide(&mut self, branch: &Branch) -> Result<(Branch, Branch)> {
                // Deliberately revisit the same logical subtree; node count is
                // not a bound on the number of actual solver visits.
                Ok((*branch, *branch))
            }
        }
        let work = ProofWork::new(1_000);
        let mut solver = Repeated {
            base: GlobalSolver::new(),
        };
        solver.base.set_proof_work(Some(&work)).unwrap();
        let branch = [None; MAX_SOLVER_TREES];
        assert!(matches!(
            solver.solve_branch(&branch),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert!(solver.base.branches_visited > 0);
        assert!(solver.base.branches_visited < MAX_SOLVE_BRANCHES);
        assert_eq!(solver.base.solve_depth, 0);
        assert!(work.is_disabled());
        solver.base.branches_visited = 0;
        assert!(matches!(
            solver.solve_branch(&branch),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert_eq!(solver.base.branches_visited, 0);
        assert_eq!(solver.base.solve_depth, 0);
        let replacement = ProofWork::new(16_000);
        assert!(solver.base.set_proof_work(Some(&replacement)).is_err());
        assert!(
            replacement.is_disabled(),
            "a fresh allowance cannot replace the spent owner"
        );
    }

    fn proof_single_solver() -> GlobalSolver<'static, Obj> {
        let mut solver = GlobalSolver::new();
        solver.operation = SolverOperation::Minimize;
        solver.category = OperationCategory::Minimize;
        solver.solution_requested = SolutionRequested::Single;
        solver.num_variables = 1;
        solver.tolerance_3d = 1.0e-8;
        solver.best_answer_so_far_sq = BIG_DOUBLE;
        solver
    }

    #[test]
    fn optional_proof_single_insertion_retains_exact_sort_and_opaque_debug() {
        let mut ordinary = proof_single_solver();
        let mut observed = proof_single_solver();
        let work = ProofWork::new(32_000);
        observed.set_proof_work(Some(&work)).unwrap();
        for value in [single(2.0, 0.2), single(1.0, 0.1)] {
            // The second insertion is before the existing item, exercising
            // insert_at's hidden split_off tail despite spare primary capacity.
            ordinary
                .add_sorted_solution(&value, SortKey::BySolutionValue, true)
                .unwrap();
            observed
                .add_sorted_solution(&value, SortKey::BySolutionValue, true)
                .unwrap();
        }
        assert_eq!(ordinary.solutions.len(), 1);
        assert_eq!(
            observed.solutions.get_at(0).unwrap().start.solution_value,
            1.0
        );
        assert_eq!(format!("{ordinary:?}"), format!("{observed:?}"));
        assert!(!format!("{observed:?}").contains("proof_work"));
        assert!(!work.is_disabled());
    }

    #[test]
    fn optional_proof_declines_before_consuming_or_mutating_the_single_sort() {
        let mut solver = proof_single_solver();
        solver
            .add_sorted_solution(&single(2.0, 0.2), SortKey::BySolutionValue, true)
            .unwrap();
        let work = ProofWork::new(1_000);
        solver.set_proof_work(Some(&work)).unwrap();
        let before = format!("{solver:?}");
        assert!(matches!(
            solver.add_sorted_solution(&single(1.0, 0.1), SortKey::BySolutionValue, true),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert_eq!(format!("{solver:?}"), before);
        assert!(work.is_disabled());
        assert_eq!(
            solver.solutions.get_at(0).unwrap().start.solution_value,
            2.0
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
