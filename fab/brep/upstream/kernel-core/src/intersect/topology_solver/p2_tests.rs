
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

    // ---- #26758: a straight query's segment cull -----------------------------------------

    thread_local! {
        /// Test only: switches the segment cull off, so a test compares the solves with
        /// it against the solves without it (the box cull alone, as before #26758).
        pub(crate) static SEGMENT_CULL_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    thread_local! {
        /// Test only: how many object tolerances the segment cull looked up
        /// ([`TopologySolver::object_tolerance`]), so a test can show a B-rep cache's
        /// objects need none.
        pub(crate) static TOLERANCE_LOOKUPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }

    /// Runs `f` with the segment cull off ([`SEGMENT_CULL_OFF`]), restoring it after.
    pub(crate) fn without_segment_cull<T>(f: impl FnOnce() -> T) -> T {
        SEGMENT_CULL_OFF.with(|c| c.set(true));
        let out = f();
        SEGMENT_CULL_OFF.with(|c| c.set(false));
        out
    }

    fn pt([x, y, z]: [f64; 3]) -> Point3 {
        Point3::new(x, y, z)
    }

    fn unit_box() -> Extent3d {
        Extent3d::from_points(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0))
    }

    /// A review case on #26759: a line through the origin whose base point is far
    /// away. Its computed ends round by more than the cull's reach, so the segment between
    /// them misses the origin's box by more than the reach, although the exact line passes
    /// through the origin: the cull would drop a vertex there that the box cull keeps.
    /// The ends' rounding enclosure from `Line::segment_over`, which `query_segment` adds
    /// twice to the slack, brings the origin back within reach.
    #[test]
    fn a_far_line_s_rounded_ends_are_padded_by_their_enclosure() {
        use crate::curve::line::Line;
        use crate::math::Vec3;
        let line = Line::infinite(
            Point3::new(-6e11, -8e11, 0.0),
            Vec3::new(6e11, 8e11, 0.0),
            3,
            false,
        );
        let h = 1.0 / 67_108_864.0; // 2^-26
        let [(a, a_error), (b, b_error)] = line
            .segment_over(&Extent1d::from_min_max(1.0 - h, 1.0 + h))
            .unwrap();
        let origin = Extent3d::from_point(Point3::ZERO);
        // the solve tolerance and two default zones, about the reach of this query
        let reach = 2.1e-5;
        assert!(
            !segment_meets_box([a, b], &origin, reach),
            "the rounded ends alone reach the origin, so this case shows nothing"
        );
        let rounding = 2.0 * a_error.max(b_error);
        assert!(
            segment_meets_box([a, b], &origin, reach + rounding),
            "{rounding}"
        );
    }

    /// A review case on #26759: a segment whose finite ends lie near the double range on
    /// either side (-1e308 to 1e308) overflows its step to infinity. Such a segment now
    /// keeps every box explicitly. (Before, the overflowing axis gave the parameters
    /// [0, 0], and the margin, which grows with the coordinates to about 1e294, let every
    /// other axis pass, so the box was kept as well: this pins the behaviour, it does not
    /// catch an old loss.)
    #[test]
    fn a_segment_whose_step_overflows_keeps_the_box() {
        let along_x = [Point3::new(-1e308, 0.0, 0.0), Point3::new(1e308, 0.0, 0.0)];
        let at_origin = Extent3d::from_point(Point3::ZERO);
        assert!(segment_meets_box(along_x, &at_origin, 1e-6));
        let beside = Extent3d::from_point(Point3::new(5.0, 0.0, 0.0));
        assert!(segment_meets_box(along_x, &beside, 1e-6));
    }

    /// A tolerance the cull cannot trust (NaN or infinite) gives no reach, so the object
    /// is kept for its exact solve; `f64::max(NaN, 0.0)` is 0.0, which would have culled
    /// with no tolerance at all. Negative tolerances count as zero.
    #[test]
    fn a_tolerance_that_is_nan_or_infinite_gives_no_reach() {
        assert_eq!(sum_of_tolerances(&[1e-6, 2e-6, 0.0]), Some(1e-6 + 2e-6));
        assert_eq!(sum_of_tolerances(&[1e-6, -5.0]), Some(1e-6));
        assert_eq!(sum_of_tolerances(&[1e-6, f64::NAN]), None);
        assert_eq!(sum_of_tolerances(&[f64::NAN, 1e-6]), None);
        assert_eq!(sum_of_tolerances(&[1e-6, f64::INFINITY]), None);
        assert_eq!(sum_of_tolerances(&[f64::MAX, f64::MAX]), None);
    }

    /// A segment through the box, one ending inside it, and one along a face meet it; a
    /// segment wholly to one side does not.
    #[test]
    fn a_segment_meets_the_boxes_it_crosses_and_no_other() {
        let b = unit_box();
        let meets = |a: [f64; 3], e: [f64; 3]| segment_meets_box([pt(a), pt(e)], &b, 0.0);
        assert!(meets([-1.0, 0.5, 0.5], [2.0, 0.5, 0.5]));
        assert!(meets([0.5, 0.5, 0.5], [9.0, 9.0, 9.0]));
        assert!(meets([-1.0, 0.0, 0.0], [2.0, 0.0, 0.0])); // along an edge
        assert!(meets([0.2, 0.3, 0.4], [0.2, 0.3, 0.4])); // a point inside
        assert!(!meets([2.0, -1.0, 0.5], [2.0, 3.0, 0.5]));
        assert!(!meets([-3.0, -3.0, 0.5], [-1.0, -1.0, 0.5]));
    }

    /// The case the cull is for: an oblique segment whose own box holds the box, though
    /// the segment passes beside it. The box cull keeps it; the segment cull does not.
    #[test]
    fn an_oblique_segment_beside_a_box_misses_it_though_its_box_holds_it() {
        let b = unit_box();
        let segment = [Point3::new(-10.0, -8.0, 0.5), Point3::new(10.0, 12.0, 0.5)];
        let segment_box = Extent3d::from_points(segment[0], segment[1]);
        assert!(
            !segment_box.are_disjoint(&b, 0.0),
            "the segment's box holds the box"
        );
        assert!(!segment_meets_box(segment, &b, 0.0));
        // The tolerance grows the box along each axis (a superset of the points within
        // it, so the test errs only towards keeping): the line y = x + 2 meets the box
        // grown by m, [-m, 1 + m]^2, from m = 1/2, though its true distance from the box
        // is 1 / sqrt 2.
        assert!(!segment_meets_box(segment, &b, 0.45));
        assert!(segment_meets_box(segment, &b, 0.55));
    }

    /// The tolerance grows the box on every side: a segment that passes within `tol`
    /// of a face, an edge or a corner meets it; one just beyond does not.
    #[test]
    fn the_tolerance_grows_the_box() {
        let b = unit_box();
        let tol = 1e-3;
        let beside = |d: f64| {
            [
                Point3::new(-1.0, 1.0 + d, 0.5),
                Point3::new(2.0, 1.0 + d, 0.5),
            ]
        };
        assert!(segment_meets_box(beside(0.9 * tol), &b, tol));
        assert!(!segment_meets_box(beside(1.1 * tol), &b, tol));
        // past a corner, diagonally: within tol of (1, 1, 1) along each axis
        let corner = [
            Point3::new(1.0 + 0.9 * tol, 1.0 + 0.9 * tol, -5.0),
            Point3::new(1.0 + 0.9 * tol, 1.0 + 0.9 * tol, 5.0),
        ];
        assert!(segment_meets_box(corner, &b, tol));
        // a segment ending short of the box by less than tol meets it
        let short = [
            Point3::new(-1.0, 0.5, 0.5),
            Point3::new(-0.5 * tol, 0.5, 0.5),
        ];
        assert!(segment_meets_box(short, &b, tol));
        let shorter = [
            Point3::new(-1.0, 0.5, 0.5),
            Point3::new(-2.0 * tol, 0.5, 0.5),
        ];
        assert!(!segment_meets_box(shorter, &b, tol));
    }

    /// Far from the origin the rounding margin keeps a segment through the box's face
    /// meeting it, in every direction along each axis.
    #[test]
    fn a_segment_touching_a_far_box_meets_it_in_both_directions() {
        let far = 1.0e6;
        let b = Extent3d::from_points(
            Point3::new(far, far, far),
            Point3::new(far + 1.0, far + 1.0, far + 1.0),
        );
        for axis in 0..3 {
            let mut a = [far + 0.5; 3];
            let mut e = [far + 0.5; 3];
            if let (Some(a), Some(e)) = (a.get_mut(axis), e.get_mut(axis)) {
                *a = far - 10.0;
                *e = far; // ends on the box's face
            }
            for [from, to] in [[a, e], [e, a]] {
                assert!(segment_meets_box([pt(from), pt(to)], &b, 0.0));
            }
        }
    }

    /// An empty box, a non-finite segment or tolerance answer true: the box cull, run
    /// first, decides those.
    #[test]
    fn undefined_input_leaves_the_decision_to_the_box_cull() {
        let segment = [Point3::new(5.0, 5.0, 5.0), Point3::new(6.0, 6.0, 6.0)];
        assert!(segment_meets_box(segment, &Extent3d::new(), 0.0));
        let nan = [Point3::new(f64::NAN, 5.0, 5.0), Point3::new(6.0, 6.0, 6.0)];
        assert!(segment_meets_box(nan, &unit_box(), 0.0));
        let inf = [
            Point3::new(f64::INFINITY, 5.0, 5.0),
            Point3::new(6.0, 6.0, 6.0),
        ];
        assert!(segment_meets_box(inf, &unit_box(), 0.0));
        assert!(segment_meets_box(segment, &unit_box(), f64::NAN));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
