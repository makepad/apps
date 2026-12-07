
    use super::*;
    use crate::curve::line::{BoundedLineOptions, Line};
    use crate::geom::solution_array::ObjectKind;
    use crate::math::det;

    /// Free-standing test objects: vertices `(point, tolerance)` and curves.
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub(crate) enum Obj {
        Vertex(usize),
        Curve(usize, Extent1d),
        Edge(usize),
        Analytic(usize),
        Face(usize),
        Surface(usize),
    }

    impl SolutionObject for Obj {
        fn kind(&self) -> ObjectKind {
            match self {
                Obj::Vertex(_) => ObjectKind::Vertex,
                Obj::Curve(..) | Obj::Analytic(_) => ObjectKind::Curve,
                Obj::Edge(_) => ObjectKind::Edge,
                Obj::Face(_) => ObjectKind::Face,
                Obj::Surface(_) => ObjectKind::Surface,
            }
        }

        fn natural_interval(&self) -> Option<Extent1d> {
            match self {
                Obj::Curve(_, i) => Some(*i),
                _ => None,
            }
        }
    }

    pub(crate) struct Scene {
        vertices: Vec<(Point3, f64)>,
        curves: Vec<Curve>,
        edges: Vec<(usize, Extent1d)>,
    }

    impl TopologyObjects<Obj> for Scene {
        fn object_zone_tol_3d(&self, k: &Kernel, object: Obj) -> Result<f64> {
            let system = || zone_tol_3d(k, SmallTopoType::NormalSize);
            match object {
                Obj::Vertex(_) => self.vertex_tolerance(object),
                Obj::Edge(_) => self.edge_tolerance(object),
                Obj::Curve(..) => match self.curve_edge(object)? {
                    Some(edge) => self.edge_tolerance(edge),
                    None => Ok(system()),
                },
                Obj::Analytic(_) | Obj::Surface(_) => Ok(system()),
                Obj::Face(_) => self.face_tolerance(object),
            }
        }
        fn shape_member_object(&self, member: ShapeMember) -> Result<Obj> {
            match member {
                ShapeMember::Vertex((_, key)) => Ok(Obj::Vertex(key.index() as usize)),
                ShapeMember::Edge((_, key)) => Ok(Obj::Edge(key.index() as usize)),
                ShapeMember::Face((_, key)) => Ok(Obj::Face(key.index() as usize)),
                ShapeMember::Other => {
                    Err(SolidError::invalid_input("test mapping", "not a member"))
                }
            }
        }
        fn curve(&self, object: Obj) -> Result<&Curve> {
            match object {
                Obj::Curve(i, _) => self.curves.get(i).ok_or(SolidError::sm_err("curve")),
                _ => Err(SolidError::sm_err("curve")),
            }
        }
        fn analytic_curve_handle(&self, curve: Obj) -> Option<Obj> {
            match curve {
                Obj::Curve(i, _) => Some(Obj::Analytic(i)),
                _ => None,
            }
        }
        fn vertex_point(&self, vertex: Obj) -> Result<Point3> {
            match vertex {
                Obj::Vertex(i) => Ok(self.vertices[i].0),
                _ => Err(SolidError::sm_err("vertex")),
            }
        }
        fn vertex_tolerance(&self, vertex: Obj) -> Result<f64> {
            match vertex {
                Obj::Vertex(i) => Ok(self.vertices[i].1),
                _ => Err(SolidError::sm_err("vertex")),
            }
        }
        fn curve_edge(&self, curve: Obj) -> Result<Option<Obj>> {
            Ok(match curve {
                Obj::Curve(i, _) => self.edges.iter().position(|e| e.0 == i).map(Obj::Edge),
                _ => None,
            })
        }
        fn edge_curve(&self, edge: Obj) -> Result<Option<Obj>> {
            match edge {
                Obj::Edge(i) => {
                    let c = self.edges[i].0;
                    Ok(Some(Obj::Curve(c, self.curves[c].natural_interval())))
                }
                _ => Ok(None),
            }
        }
        fn edge_interval(&self, edge: Obj) -> Result<Extent1d> {
            match edge {
                Obj::Edge(i) => Ok(self.edges[i].1),
                _ => Err(SolidError::sm_err("edge")),
            }
        }
        fn edge_tolerance(&self, edge: Obj) -> Result<f64> {
            // SmEdge's default tolerance (the point/edge solve reads it for the cache)
            match edge {
                Obj::Edge(_) => Ok(0.0),
                _ => Err(SolidError::sm_err("edge")),
            }
        }
        fn surface_face(&self, _surface: Obj) -> Result<Option<Obj>> {
            Ok(None)
        }
        fn face_surface(&self, face: Obj) -> Result<Obj> {
            match face {
                Obj::Face(index) => Ok(Obj::Surface(index)),
                _ => Err(SolidError::sm_err("face")),
            }
        }
        fn surface(&self, _surface: Obj) -> Result<&Surface> {
            Err(SolidError::sm_err("surface"))
        }
        fn face_uv_domain(&self, _face: Obj) -> Result<Extent2d> {
            Err(SolidError::sm_err("face"))
        }
        fn face_tolerance(&self, _face: Obj) -> Result<f64> {
            Err(SolidError::sm_err("face"))
        }
        fn surface_owner(&self, _surface: Obj) -> Result<Option<Obj>> {
            Ok(None)
        }
        fn shape_member(&self, _object: Obj) -> ShapeMember {
            ShapeMember::Other
        }
    }

    pub(crate) fn scene() -> Scene {
        let line = Line::bounded(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            &Extent1d::from_min_max(0.0, 10.0),
            &BoundedLineOptions::default(),
        );
        Scene {
            vertices: vec![
                (Vec3::new(3.0, 4.0, 0.0), 0.0),
                (Vec3::new(0.0, 0.0, 0.0), 0.0),
            ],
            curves: vec![Curve::from(line)],
            edges: vec![(0, Extent1d::from_min_max(2.0, 8.0))],
        }
    }

    #[test]
    fn shape_topology_keys_resolve_to_the_stored_geometry() {
        let objects = scene();
        let brep = crate::topology::BrepId::from_index(0);
        let edge = ShapeMember::Edge((brep, crate::topology::EdgeId::from_index(0)));
        let face = ShapeMember::Face((brep, crate::topology::FaceId::from_index(0)));
        let vertex = ShapeMember::Vertex((brep, crate::topology::VertexId::from_index(0)));
        assert_eq!(objects.shape_member_object(edge).unwrap(), Obj::Edge(0));
        assert_eq!(
            objects.shape_geometry_object(edge).unwrap(),
            Obj::Curve(0, Extent1d::from_min_max(0.0, 10.0))
        );
        assert_eq!(objects.shape_member_object(face).unwrap(), Obj::Face(0));
        assert_eq!(
            objects.shape_geometry_object(face).unwrap(),
            Obj::Surface(0)
        );
        assert_eq!(
            objects.shape_geometry_object(vertex).unwrap(),
            Obj::Vertex(0)
        );
    }

    #[test]
    fn constructor_sets_category_and_projection() {
        let k = Kernel::default();
        let sc = scene();
        let ts: TopologySolver<'_, '_, Obj> = TopologySolver::new(
            &k,
            &sc,
            SolverOperation::DirectedMaximize,
            SolutionRequested::All,
            1e-6,
            BIG_DOUBLE,
            &[],
        );
        assert_eq!(ts.base.category, OperationCategory::Maximize);
        assert!(ts.base.projected_operation);
        let ts: TopologySolver<'_, '_, Obj> = TopologySolver::new(
            &k,
            &sc,
            SolverOperation::Rayfire,
            SolutionRequested::All,
            1e-6,
            BIG_DOUBLE,
            &[],
        );
        assert_eq!(ts.base.category, OperationCategory::Other);
        assert!(!ts.base.projected_operation);
        assert_eq!(ts.best_answer_so_far(), None);
    }

    #[test]
    fn best_answer_for_signed_is_signed_root() {
        let k = Kernel::default();
        let sc = scene();
        let ts: TopologySolver<'_, '_, Obj> = TopologySolver::new(
            &k,
            &sc,
            SolverOperation::Signed3dDirectedMinimize,
            SolutionRequested::All,
            1e-6,
            -4.0,
            &[Vec3::new(0.0, 0.0, 1.0)],
        );
        assert_eq!(ts.best_answer_so_far(), Some(-2.0));
    }

    #[test]
    fn may_contain_answer_culls_far_boxes() {
        let k = Kernel::default();
        let sc = scene();
        let ts: TopologySolver<'_, '_, Obj> = TopologySolver::new(
            &k,
            &sc,
            SolverOperation::Intersect,
            SolutionRequested::All,
            0.1,
            BIG_DOUBLE,
            &[],
        );
        let a = Extent3d::from_bounds(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        let b = Extent3d::from_bounds(1.05, 0.0, 0.0, 2.0, 1.0, 1.0);
        let c = Extent3d::from_bounds(1.2, 0.0, 0.0, 2.0, 1.0, 1.0);
        assert!(ts.may_contain_answer(&a, &b).unwrap());
        assert!(!ts.may_contain_answer(&a, &c).unwrap());
    }

    #[test]
    fn projected_box_culling_retains_answers_within_query_tolerance() {
        let k = Kernel::default();
        let sc = scene();
        let origin = Extent3d::from_bounds(0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for (operation, sign) in [
            (SolverOperation::ProjectedMinimize, 1.0),
            (SolverOperation::ProjectedMaximize, -1.0),
        ] {
            let ts: TopologySolver<'_, '_, Obj> = TopologySolver::new(
                &k,
                &sc,
                operation,
                SolutionRequested::All,
                1e-5,
                1.0,
                &[Vec3::new(0.0, 0.0, 2.0)],
            );
            // The double-cross metric scales a transverse distance by four.
            for (offset, retained) in [(5e-6, true), (2e-5, false)] {
                let x = (1.0 + sign * offset) / 4.0;
                let point = Extent3d::from_bounds(x, 0.0, 0.0, x, 0.0, 0.0);
                assert_eq!(ts.may_contain_answer(&origin, &point).unwrap(), retained);
            }
        }
    }

    #[test]
    fn directed_culling_keeps_admissible_answers_and_culls_the_rest() {
        // View normal Z, direction Y.
        let k = Kernel::default();
        let sc = scene();
        let solver = |operation, best| -> TopologySolver<'_, '_, Obj> {
            TopologySolver::new(
                &k,
                &sc,
                operation,
                SolutionRequested::All,
                1e-5,
                best,
                &[Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 1.0, 0.0)],
            )
        };
        let point = |x: f64, y: f64, z: f64| Extent3d::from_bounds(x, y, z, x, y, z);
        let origin = point(0.0, 0.0, 0.0);
        let ops = [
            SolverOperation::DirectedMinimize,
            SolverOperation::SignedDirectedMinimize,
            SolverOperation::DirectedMaximize,
        ];
        for op in ops {
            let best = if op == SolverOperation::DirectedMaximize {
                0.0
            } else {
                1e6
            };
            let ts = solver(op, best);
            // A directed answer at distance 10, along and against the direction,
            // and one with a view-direction offset (z is projected away).
            for target in [
                point(0.0, 10.0, 0.0),
                point(0.0, -10.0, 0.0),
                point(0.0, 10.0, 5.0),
            ] {
                assert!(
                    ts.may_contain_answer(&origin, &target).unwrap(),
                    "{op:?} {target:?}"
                );
            }
            // 1 degree off the direction is admitted; 45 degrees is not.
            let one = 10.0 * det::tan(1.0_f64.to_radians());
            assert!(ts
                .may_contain_answer(&origin, &point(one, 10.0, 0.0))
                .unwrap());
            assert!(!ts
                .may_contain_answer(&origin, &point(10.0, 10.0, 0.0))
                .unwrap());
        }
        // Value bounds keep answers within tolerance and cull the rest.
        let min = solver(SolverOperation::DirectedMinimize, 1.0);
        assert!(min
            .may_contain_answer(&origin, &point(0.0, 1.0 + 5e-6, 0.0))
            .unwrap());
        assert!(!min
            .may_contain_answer(&origin, &point(0.0, 1.0 + 2e-5, 0.0))
            .unwrap());
        let max = solver(SolverOperation::DirectedMaximize, 1.0);
        assert!(max
            .may_contain_answer(&origin, &point(0.0, 1.0 - 5e-6, 0.0))
            .unwrap());
        assert!(!max
            .may_contain_answer(&origin, &point(0.0, 1.0 - 2e-5, 0.0))
            .unwrap());
    }

    #[test]
    fn point_vertex_minimize_adds_distance() {
        let k = Kernel::default();
        let sc = scene();
        let mut ts: TopologySolver<'_, '_, Obj> = TopologySolver::new(
            &k,
            &sc,
            SolverOperation::Minimize,
            SolutionRequested::All,
            1e-6,
            BIG_DOUBLE,
            &[],
        );
        let mut ls = LocalSolver::new(LocalSolverKind::PointVertex, false, None);
        ls.set_point(Vec3::new(0.0, 0.0, 0.0));
        ls.solve_it(&k, &mut ts, None, Some(Obj::Vertex(0)))
            .unwrap();
        assert_eq!(ts.base.solutions.len(), 1);
        let s = ts.base.solutions.get(0).unwrap();
        assert_eq!(s.start.solution_value, 5.0);
        assert_eq!(s.num_objects, 1);
        assert_eq!(s.objects[0], Some(Obj::Vertex(0)));
    }

    #[test]
    fn abstract_solver_and_null_face_inputs_fail() {
        let k = Kernel::default();
        let sc = scene();
        let mut ts: TopologySolver<'_, '_, Obj> = TopologySolver::new(
            &k,
            &sc,
            SolverOperation::Minimize,
            SolutionRequested::All,
            1e-6,
            BIG_DOUBLE,
            &[],
        );
        let mut ls = LocalSolver::new(LocalSolverKind::Curve, false, None);
        let e = ls.solve_it(&k, &mut ts, None, None).unwrap_err();
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR), "{e}");
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::AbstractLocalSolver),
            "{e}"
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::Unsupported, "{e}");
        let mut ls = LocalSolver::new(LocalSolverKind::FaceFace, false, None);
        let e = ls.solve_it(&k, &mut ts, None, None).unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER), "{e}");
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::NoObjectToSolve),
            "{e}"
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e}");
    }

    #[test]
    fn face_point_classify_reads_the_face_the_adapter_names() {
        use crate::geom::object::ObjectRef;
        use crate::surface::trim_srf_cache::{POINT_CLASS_FACE, POINT_CLASS_VERTEX};
        use crate::topology::brep_cache::{arena_identity, BrepObjects, CacheObject};
        use crate::topology::{Brep, BrepId, EdgeuseId};
        let k = Kernel::default();
        let gap = |r: Result<i32>| {
            matches!(
                r,
                Err(SolidError::Unported {
                    unit: "query.face_p2",
                    ..
                })
            )
        };
        // an adapter without B-rep faces
        let sc = scene();
        let uv = Vec2::new(0.25, 0.5);
        assert!(gap(face_point_classify(
            &k,
            &sc,
            Obj::Face(0),
            uv,
            1e-6,
            true,
            true
        )));

        let owner_of = |_: ObjectRef| None;
        let mut b = Brep::new();
        let f = crate::query::face::p2::tests::square(&mut b);
        let objects = BrepObjects {
            preparation: None,
            brep: &b,
            brep_id: BrepId::from_index(0),
            cache: None,
            keys: &arena_identity,
            owner_of: &owner_of,
        };
        let classify = |face, uv| face_point_classify(&k, &objects, face, uv, 1e-6, true, true);
        let face = CacheObject::Face(f);
        assert_eq!(classify(face, uv).unwrap(), POINT_CLASS_FACE);
        assert_eq!(
            classify(face, Vec2::new(1.0, 1.0)).unwrap(),
            POINT_CLASS_VERTEX
        );
        assert_eq!(
            classify(face, Vec2::new(2.0, 0.5)).unwrap(),
            POINT_CLASS_UNKNOWN
        );
        // a handle the adapter does not resolve to a face
        assert!(gap(classify(CacheObject::Surface(f), uv)));

        // the read-only classification cannot create a missing UV trim
        let mut b = Brep::new();
        let f = crate::query::face::p2::tests::square(&mut b);
        for i in 0..4 {
            b.edgeuse_mut(EdgeuseId::from_index(i))
                .unwrap()
                .uv_trim_curve = None;
        }
        let objects = BrepObjects {
            preparation: None,
            brep: &b,
            ..objects
        };
        assert!(matches!(
            face_point_classify(&k, &objects, CacheObject::Face(f), uv, 1e-6, true, true),
            Err(SolidError::Unported { .. })
        ));
    }

    #[test]
    fn point_edge_names_the_edge() {
        let k = Kernel::default();
        let sc = scene();
        let mut ts: TopologySolver<'_, '_, Obj> = TopologySolver::new(
            &k,
            &sc,
            SolverOperation::Minimize,
            SolutionRequested::All,
            1e-6,
            BIG_DOUBLE,
            &[],
        );
        let mut ls = LocalSolver::new(LocalSolverKind::VertexEdge, false, None);
        let curve = Obj::Curve(0, sc.curves[0].natural_interval());
        ls.solve_it(&k, &mut ts, Some(Obj::Vertex(0)), Some(curve))
            .unwrap();
        let s = ts.base.solutions.get(0).unwrap();
        assert_eq!(s.objects[0], Some(Obj::Vertex(0)));
        assert_eq!(s.objects[1], Some(Obj::Edge(0)));
        assert!((s.start.solution_value - 4.0).abs() < 1e-12);
        assert!((s.start.parameters[0] - 3.0).abs() < 1e-12);
    }

    #[test]
    fn wr62_rayfire_vertex_just_behind_start_snaps_to_zero() {
        let k = Kernel::default();

        let behind_in_tol = 1.0 - 1.0e-13;
        let raw_param = behind_in_tol - 1.0;
        assert!(raw_param < 0.0);
        assert!(raw_param >= -EFF_ZERO);

        let sc = Scene {
            vertices: vec![
                (Vec3::new(behind_in_tol, 0.0, 0.0), 0.0),
                (Vec3::new(1.0 - 1.0e-11, 0.0, 0.0), 0.0),
                (Vec3::new(1.0, 0.0, 0.0), 0.0),
                (Vec3::new(1000.0 - 8.0e-10, 5.0e-10, 0.0), 0.0),
            ],
            curves: Vec::new(),
            edges: Vec::new(),
        };
        let ray = [Vec3::new(1.0, 0.0, 0.0)];

        // PointVertex in both swap orders snaps in-tolerance behind-start vertices to +0.0.
        for (swap, obj1, obj2) in [
            (false, None, Some(Obj::Vertex(0))),
            (true, Some(Obj::Vertex(0)), None),
        ] {
            let mut ts = TopologySolver::new(
                &k,
                &sc,
                SolverOperation::Rayfire,
                SolutionRequested::All,
                1e-6,
                BIG_DOUBLE,
                &ray,
            );
            let mut ls = LocalSolver::new(LocalSolverKind::PointVertex, swap, None);
            ls.set_point(Vec3::new(1.0, 0.0, 0.0));
            ls.solve_it(&k, &mut ts, obj1, obj2).unwrap();
            assert_eq!(ts.base.solutions.len(), 1);
            let sol = ts.base.solutions.get(0).unwrap();
            assert_eq!(sol.start.solution_value, 0.0);
            assert!(sol.start.solution_value.is_sign_positive());
            assert_eq!(sol.num_objects, 1);
            assert_eq!(sol.objects[0], Some(Obj::Vertex(0)));
        }

        // VertexVertex inherits SmTLSPointVertex::SolveIt in both swap orders.
        for (swap, obj1, obj2, expected_objs) in [
            (
                false,
                Some(Obj::Vertex(2)),
                Some(Obj::Vertex(0)),
                [Some(Obj::Vertex(2)), Some(Obj::Vertex(0))],
            ),
            (
                true,
                Some(Obj::Vertex(0)),
                Some(Obj::Vertex(2)),
                [Some(Obj::Vertex(0)), Some(Obj::Vertex(2))],
            ),
        ] {
            let mut ts = TopologySolver::new(
                &k,
                &sc,
                SolverOperation::Rayfire,
                SolutionRequested::All,
                1e-6,
                BIG_DOUBLE,
                &ray,
            );
            let mut ls = LocalSolver::new(LocalSolverKind::VertexVertex, swap, None);
            ls.solve_it(&k, &mut ts, obj1, obj2).unwrap();
            assert_eq!(ts.base.solutions.len(), 1);
            let sol = ts.base.solutions.get(0).unwrap();
            assert_eq!(sol.start.solution_value, 0.0);
            assert!(sol.start.solution_value.is_sign_positive());
            assert_eq!(sol.num_objects, 2);
            assert_eq!([sol.objects[0], sol.objects[1]], expected_objs);
        }

        // Scaled origin (scale = 1000.0 => -EFF_ZERO * scale = -1e-9) with lateral offset
        // within tol = 1e-9 from the snapped start point (1000, 0, 0).
        let mut ts = TopologySolver::new(
            &k,
            &sc,
            SolverOperation::Rayfire,
            SolutionRequested::All,
            1.0e-9,
            BIG_DOUBLE,
            &ray,
        );
        let mut ls = LocalSolver::new(LocalSolverKind::PointVertex, false, None);
        ls.set_point(Vec3::new(1000.0, 0.0, 0.0));
        ls.solve_it(&k, &mut ts, None, Some(Obj::Vertex(3)))
            .unwrap();
        assert_eq!(ts.base.solutions.len(), 1);
        let sol = ts.base.solutions.get(0).unwrap();
        assert_eq!(sol.start.solution_value, 0.0);
        assert!(sol.start.solution_value.is_sign_positive());

        // Vertex outside -EFF_ZERO * scale behind start is rejected.
        let mut ts = TopologySolver::new(
            &k,
            &sc,
            SolverOperation::Rayfire,
            SolutionRequested::All,
            1e-6,
            BIG_DOUBLE,
            &ray,
        );
        let mut ls = LocalSolver::new(LocalSolverKind::PointVertex, false, None);
        ls.set_point(Vec3::new(1.0, 0.0, 0.0));
        ls.solve_it(&k, &mut ts, None, Some(Obj::Vertex(1)))
            .unwrap();
        assert!(ts.base.solutions.is_empty());
    }

    #[test]
    fn wr62_rayfire_swapped_order_keeps_positive_distance() {
        use crate::geom::tree::NodeGeomType;

        let k = Kernel::default();
        let behind = 1.0 - 1.0e-13;
        let sc = Scene {
            vertices: vec![
                (Vec3::new(1.0, 0.0, 0.0), 0.0),
                (Vec3::new(3.0, 0.0, 0.0), 0.0),
                (Vec3::new(6.0, 0.0, 0.0), 0.0),
                (Vec3::new(behind, 0.0, 0.0), 0.0),
            ],
            curves: Vec::new(),
            edges: Vec::new(),
        };
        let ray = [Vec3::new(1.0, 0.0, 0.0)];

        // Single vertex ahead at distance +2.0 keeps +2.0 in both swap orders.
        for swap in [false, true] {
            let (pv1, pv2) = if swap {
                (Some(Obj::Vertex(1)), None)
            } else {
                (None, Some(Obj::Vertex(1)))
            };
            let mut ts = TopologySolver::new(
                &k,
                &sc,
                SolverOperation::Rayfire,
                SolutionRequested::All,
                1e-6,
                BIG_DOUBLE,
                &ray,
            );
            let mut ls = LocalSolver::new(LocalSolverKind::PointVertex, swap, None);
            ls.set_point(Vec3::new(1.0, 0.0, 0.0));
            ls.solve_it(&k, &mut ts, pv1, pv2).unwrap();
            assert_eq!(ts.base.solutions.len(), 1);
            let sol = ts.base.solutions.get(0).unwrap();
            assert_eq!(sol.start.solution_value, 2.0);
            assert_eq!(sol.objects[0], Some(Obj::Vertex(1)));

            let (vv1, vv2, expected_objs) = if swap {
                (
                    Some(Obj::Vertex(1)),
                    Some(Obj::Vertex(0)),
                    [Some(Obj::Vertex(1)), Some(Obj::Vertex(0))],
                )
            } else {
                (
                    Some(Obj::Vertex(0)),
                    Some(Obj::Vertex(1)),
                    [Some(Obj::Vertex(0)), Some(Obj::Vertex(1))],
                )
            };
            let mut ts = TopologySolver::new(
                &k,
                &sc,
                SolverOperation::Rayfire,
                SolutionRequested::All,
                1e-6,
                BIG_DOUBLE,
                &ray,
            );
            let mut ls = LocalSolver::new(LocalSolverKind::VertexVertex, swap, None);
            ls.solve_it(&k, &mut ts, vv1, vv2).unwrap();
            assert_eq!(ts.base.solutions.len(), 1);
            let sol = ts.base.solutions.get(0).unwrap();
            assert_eq!(sol.start.solution_value, 2.0);
            assert_eq!([sol.objects[0], sol.objects[1]], expected_objs);
        }

        // Two vertices ahead at distances 2.0 (Vertex(1)) and 5.0 (Vertex(2)) solved in
        // swapped order keep +2.0 and cull +5.0 instead of negating and evicting the nearer hit.
        let mut ts = TopologySolver::new(
            &k,
            &sc,
            SolverOperation::Rayfire,
            SolutionRequested::All,
            1e-6,
            BIG_DOUBLE,
            &ray,
        );
        let mut ls = LocalSolver::new(LocalSolverKind::PointVertex, true, None);
        ls.set_point(Vec3::new(1.0, 0.0, 0.0));
        ls.solve_it(&k, &mut ts, Some(Obj::Vertex(1)), None)
            .unwrap();
        ls.solve_it(&k, &mut ts, Some(Obj::Vertex(2)), None)
            .unwrap();
        assert_eq!(ts.base.solutions.len(), 1);
        let sol = ts.base.solutions.get(0).unwrap();
        assert_eq!(sol.start.solution_value, 2.0);
        assert_eq!(sol.objects[0], Some(Obj::Vertex(1)));

        // End-to-end solve_trees on Rayfire with a behind-within-EFF_ZERO vertex and a
        // farther vertex ahead snaps the nearest hit to 0.0 and culls the rest.
        let query = Tree::from_point(Vec3::new(1.0, 0.0, 0.0), 0.0, true);
        let mut vtree = Tree::new_spatial(&Extent3d::from_bounds(0.0, -1.0, -1.0, 7.0, 1.0, 1.0));
        vtree
            .add_to_spatial_tree(
                &Extent3d::from_bounds(behind, 0.0, 0.0, behind, 0.0, 0.0),
                Some(Obj::Vertex(3)),
                NodeGeomType::Default,
            )
            .unwrap();
        vtree
            .add_to_spatial_tree(
                &Extent3d::from_bounds(3.0, 0.0, 0.0, 3.0, 0.0, 0.0),
                Some(Obj::Vertex(1)),
                NodeGeomType::Default,
            )
            .unwrap();
        let mut ts = TopologySolver::new(
            &k,
            &sc,
            SolverOperation::Rayfire,
            SolutionRequested::All,
            1e-6,
            BIG_DOUBLE,
            &ray,
        );
        let mut ls = LocalSolver::new(LocalSolverKind::PointVertex, false, None);
        ls.set_point(Vec3::new(1.0, 0.0, 0.0));
        ts.solve_trees(&query, &vtree, &mut ls).unwrap();
        assert_eq!(ts.base.solutions.len(), 1);
        let sol = ts.base.solutions.get(0).unwrap();
        assert_eq!(sol.start.solution_value, 0.0);
        assert!(sol.start.solution_value.is_sign_positive());
        assert_eq!(sol.objects[0], Some(Obj::Vertex(3)));
    }

    #[test]
    fn wr62_non_rayfire_operations_unchanged() {
        let k = Kernel::default();
        let sc = Scene {
            vertices: vec![
                (Vec3::new(5.0, 0.0, 0.0), 0.0),
                (Vec3::new(-2.0, 0.0, 0.0), 0.0),
                (Vec3::new(1.0, 0.0, 0.0), 0.0),
            ],
            curves: Vec::new(),
            edges: Vec::new(),
        };
        let dir_x = [Vec3::new(1.0, 0.0, 0.0)];
        let proj_vecs = [Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 0.0)];

        // Signed3dDirectedMinimize still preserves signed distances and swap negation.
        for (vi, swap, expected) in [
            (0, false, 4.0),
            (0, true, -4.0),
            (1, false, -3.0),
            (1, true, 3.0),
        ] {
            let (obj1, obj2) = if swap {
                (Some(Obj::Vertex(vi)), Some(Obj::Vertex(2)))
            } else {
                (Some(Obj::Vertex(2)), Some(Obj::Vertex(vi)))
            };
            let mut ts = TopologySolver::new(
                &k,
                &sc,
                SolverOperation::Signed3dDirectedMinimize,
                SolutionRequested::All,
                1e-6,
                BIG_DOUBLE,
                &dir_x,
            );
            let mut ls = LocalSolver::new(LocalSolverKind::VertexVertex, swap, None);
            ls.solve_it(&k, &mut ts, obj1, obj2).unwrap();
            assert_eq!(ts.base.solutions.len(), 1);
            assert_eq!(
                ts.base.solutions.get(0).unwrap().start.solution_value,
                expected
            );
        }

        // Minimize, Maximize, Intersect, AtDistance, and SignedDirectedMinimize remain exact.
        let empty_vecs: &[Vec3] = &[];
        for (op, best, at_dist, vecs, pt, vi, swap, expected) in [
            (
                SolverOperation::Minimize,
                BIG_DOUBLE,
                None,
                empty_vecs,
                Vec3::new(1.0, 0.0, 0.0),
                0,
                false,
                4.0,
            ),
            (
                SolverOperation::Maximize,
                0.0,
                None,
                empty_vecs,
                Vec3::new(1.0, 0.0, 0.0),
                0,
                false,
                4.0,
            ),
            (
                SolverOperation::Intersect,
                BIG_DOUBLE,
                None,
                empty_vecs,
                Vec3::new(5.0, 0.0, 0.0),
                0,
                false,
                0.0,
            ),
            (
                SolverOperation::AtDistance,
                BIG_DOUBLE,
                Some(4.0),
                empty_vecs,
                Vec3::new(1.0, 0.0, 0.0),
                0,
                false,
                4.0,
            ),
            (
                SolverOperation::SignedDirectedMinimize,
                BIG_DOUBLE,
                None,
                proj_vecs.as_slice(),
                Vec3::new(1.0, 0.0, 0.0),
                0,
                false,
                -4.0,
            ),
            (
                SolverOperation::SignedDirectedMinimize,
                BIG_DOUBLE,
                None,
                proj_vecs.as_slice(),
                Vec3::new(1.0, 0.0, 0.0),
                0,
                true,
                4.0,
            ),
        ] {
            let mut ts = TopologySolver::new(&k, &sc, op, SolutionRequested::All, 1e-6, best, vecs);
            if let Some(d) = at_dist {
                ts.base.set_at_distance(d);
            }
            let mut ls = LocalSolver::new(LocalSolverKind::PointVertex, swap, None);
            ls.set_point(pt);
            let (o1, o2) = if swap {
                (Some(Obj::Vertex(vi)), None)
            } else {
                (None, Some(Obj::Vertex(vi)))
            };
            ls.solve_it(&k, &mut ts, o1, o2).unwrap();
            assert_eq!(ts.base.solutions.len(), 1);
            assert_eq!(
                ts.base.solutions.get(0).unwrap().start.solution_value,
                expected
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
