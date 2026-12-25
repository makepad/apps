
    use super::*;

    /// The heap a plan holds: each face's parameters, fixed nodes, normals, triangles and poles,
    /// each spline surface's knots and control points, and each edge's polyline and face list,
    /// every list by its capacity.
    #[test]
    fn heap_bytes_counts_faces_surfaces_and_edges() {
        let face = FacePlan {
            face: 0,
            surface: Some(1),
            uv: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            fixed: vec![Vec3::ZERO],
            normals: Vec::new(),
            flip: false,
            triangles: vec![[0, 1, 2]],
            poles: Vec::new(),
        };
        let nurbs = Surface::Nurbs {
            degree: [1, 1],
            knots: [vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]],
            count: [2, 2],
            ctrl: vec![[0.0, 0.0, 0.0, 1.0]; 4],
            closed: [false, false],
        };
        let plane = Surface::Plane {
            origin: Vec3::ZERO,
            du: Vec3::X,
            dv: Vec3::Y,
        };
        let plan = TessPlan {
            surfaces: vec![plane, nurbs],
            faces: vec![face],
            edges: vec![vec![Vec3::ZERO, Vec3::X]],
            edge_faces: vec![vec![0]],
        };
        let surfaces = 2 * size_of::<Surface>() + 8 * 8 + 4 * 32;
        let faces = size_of::<FacePlan>() + 3 * 16 + 24 + 12;
        let edges = size_of::<Vec<Vec3>>() + 2 * 24 + size_of::<Vec<u32>>() + 4;
        assert_eq!(plan.heap_bytes(), surfaces + faces + edges);
        assert_eq!(TessPlan::default().heap_bytes(), 0);
    }

    /// A plan of one plane face, as a kernel's own plan type would give it.
    #[derive(Debug)]
    struct OnePlane {
        faces: Vec<FacePlan>,
    }

    impl DisplayPlan for OnePlane {
        fn surface_count(&self) -> usize {
            1
        }
        fn surface(&self, i: usize) -> Option<PlanSurface<'_>> {
            (i == 0).then_some(PlanSurface::Plane {
                origin: Vec3::ZERO,
                du: Vec3::X,
                dv: Vec3::Y,
            })
        }
        fn faces(&self) -> &[FacePlan] {
            &self.faces
        }
        fn edges(&self) -> &[Vec<Vec3>] {
            &[]
        }
        fn edge_faces(&self) -> &[Vec<u32>] {
            &[]
        }
    }

    #[test]
    fn a_plan_is_read_through_the_trait() {
        let face = FacePlan {
            surface: Some(0),
            uv: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            triangles: vec![[0, 1, 2], [0, 1, 3]],
            poles: vec![PoleNode {
                node: 2,
                rule: PoleRule::Averaged,
            }],
            ..FacePlan::default()
        };
        let plan: &dyn DisplayPlan = &OnePlane { faces: vec![face] };
        assert_eq!(plan.vertex_count(), 3);
        assert_eq!(plan.surface_count(), 1);
        assert!(matches!(plan.surface(0), Some(PlanSurface::Plane { .. })));
        assert_eq!(plan.surface(1), None);
        let f = &plan.faces()[0];
        assert_eq!(f.pole(2), Some(PoleRule::Averaged));
        assert_eq!(f.pole(0), None);
        assert!(f.has_nodes(&[0, 1, 2]));
        assert!(!f.has_nodes(&[0, 1, 3]));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
