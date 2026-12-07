
    use super::*;
    use solidcore_record::brep::{Brep, Edge, Vertex};

    /// One short cubic edge whose curve starts 4e-3 mm from its start vertex, as a STEP part
    /// had one, with the edge tolerance `edge_tol`.
    fn sliver(edge_tol: f64) -> Brep {
        let vertex = |point| Vertex {
            point,
            tolerance: 1e-7,
        };
        Brep {
            version: 1,
            tolerance: 1e-6,
            regions: Vec::new(),
            shells: Vec::new(),
            faces: Vec::new(),
            edges: vec![Edge {
                curve: Curve::Spline {
                    knots: vec![0., 0., 0., 0., 1e-3, 1e-3, 1e-3, 1e-3],
                    points: vec![
                        [0., 0., 0.],
                        [3e-4, 2e-4, 0.],
                        [6e-4, 2e-4, 0.],
                        [1e-3, 0., 0.],
                    ],
                },
                nurbs: None,
                interval: [0., 1e-3],
                vertices: [0, 1],
                tolerance: edge_tol,
                uses: Vec::new(),
            }],
            vertices: vec![vertex([0., 4e-3, 0.]), vertex([1e-3, 0., 0.])],
        }
    }

    #[test]
    fn an_edge_curve_off_its_vertex_within_its_tolerance_projects() {
        let body = sliver(1e-2);
        let read = project_edges(&body, &Plane::XY, &[0], 1e-6);
        let [Some(pieces)] = read.as_slice() else {
            panic!("the edge's curve is read between its own ends: {read:?}")
        };
        let [PlanarPiece::Spline(s)] = pieces.as_slice() else {
            panic!("{pieces:?}")
        };
        assert_eq!(s.points.first().map(|p| [p.x, p.y]), Some([0., 0.]));
        assert!(has_parallel_projection(&body, &Plane::XY, 0, 1e-6));
        let projected = projected_edge(&body, &Plane::XY, 0, 1e-6, 64, 1e6).unwrap();
        assert!(projected.is_some_and(|p| !p.is_empty()));

        // Past the edge's own tolerance the curve is not that edge's: it is not read.
        let body = sliver(1e-3);
        assert_eq!(project_edges(&body, &Plane::XY, &[0], 1e-6), vec![None]);
        assert!(!has_parallel_projection(&body, &Plane::XY, 0, 1e-6));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
