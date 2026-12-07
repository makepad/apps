
    use super::*;

    const PRECISION: f64 = 1e-3;

    #[test]
    fn a_closed_part_is_one_shell_and_a_non_manifold_one_a_shell_per_facet() {
        // A tetrahedron, and apart from it three triangles on one edge.
        let mut positions = vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        positions.extend([
            [5., 0., 0.],
            [6., 0., 0.],
            [5., 1., 0.],
            [5., -1., 0.],
            [5., 0., 1.],
        ]);
        let triangles = [
            [0, 2, 1],
            [0, 1, 3],
            [1, 2, 3],
            [2, 0, 3],
            [4, 5, 6],
            [5, 4, 7],
            [4, 5, 8],
        ];
        let parts = components(&triangles);
        let closures: Vec<_> = parts.iter().map(|p| p.closure).collect();
        assert_eq!(closures, [Closure::Closed, Closure::NonManifold]);
        let closed = component_shells(&positions, &parts[0], PRECISION).unwrap();
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].polygons.len(), 4);
        let fan = component_shells(&positions, &parts[1], PRECISION).unwrap();
        assert_eq!(fan.len(), 3);
        assert!(fan.iter().all(|shell| shell.polygons.len() == 1));
    }

    #[test]
    fn a_part_with_no_face_has_no_shell() {
        let positions = [[0., 0., 0.], [1., 0., 0.]];
        let parts = components(&[[0, 0, 1]]);
        assert!(component_shells(&positions, &parts[0], PRECISION)
            .unwrap()
            .is_empty());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
