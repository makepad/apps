
    use super::*;

    /// A quarter turn about Z, then a move by `by`.
    fn turned_and_moved(by: [f64; 3]) -> Matrix {
        [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [by[0], by[1], by[2], 1.0],
        ]
    }

    fn triangle(at: [f64; 3]) -> Mesh {
        let mut mesh = Mesh::default();
        for [x, y, z] in [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 20.0, 5.0]] {
            mesh.positions
                .push(Vec3::new(at[0] + x, at[1] + y, at[2] + z));
        }
        mesh.triangles.push([0, 1, 2]);
        mesh
    }

    fn moved(mesh: &Mesh, m: &Matrix) -> Mesh {
        let mut out = mesh.clone();
        for p in &mut out.positions {
            let [x, y, z] = affine::apply_point(m, [p.x, p.y, p.z]);
            *p = Vec3::new(x, y, z);
        }
        out
    }

    #[test]
    fn a_mesh_moved_by_the_placement_is_its_copy_far_from_the_origin_too() {
        for at in [[0.0, 0.0, 0.0], [2.0e6, -3.0e6, 1.0e6]] {
            let of = triangle(at);
            let m = turned_and_moved([40.0, -7.0, 3.0]);
            let copy = moved(&of, &m);
            assert!(mesh_is_placed_copy(&of, &copy, &m), "{at:?}");
            // Another placement, a hair past the tolerance of a 20 mm mesh, is not this copy's.
            let off = turned_and_moved([40.0 + 1e-4, -7.0, 3.0]);
            assert!(!mesh_is_placed_copy(&of, &copy, &off), "{at:?}");
            // Rounding of the copy's own coordinates is within it.
            let near = turned_and_moved([40.0 + 1e-9, -7.0, 3.0]);
            assert!(mesh_is_placed_copy(&of, &copy, &near), "{at:?}");
        }
    }

    #[test]
    fn other_triangles_vertex_counts_and_bad_numbers_are_no_copy() {
        let of = triangle([0.0; 3]);
        let m = affine::IDENTITY;
        let mut turned = of.clone();
        turned.triangles = vec![[0, 2, 1]];
        assert!(!mesh_is_placed_copy(&of, &turned, &m));
        let mut longer = of.clone();
        longer.positions.push(Vec3::new(1.0, 1.0, 1.0));
        assert!(!mesh_is_placed_copy(&of, &longer, &m));
        assert!(!mesh_is_placed_copy(&Mesh::default(), &Mesh::default(), &m));
        let mut bad = m;
        bad[3][0] = f64::NAN;
        assert!(!mesh_is_placed_copy(&of, &of, &bad));
        let mut endless = of.clone();
        endless.positions[0] = Vec3::new(f64::INFINITY, 0.0, 0.0);
        assert!(!mesh_is_placed_copy(&endless, &endless, &m));
    }

    #[test]
    fn a_copy_is_shaded_as_its_own_mesh_is() {
        let mut of = triangle([5.0, 6.0, 7.0]);
        of.normals = vec![
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let m = turned_and_moved([40.0, -7.0, 3.0]);
        // (x, y, z) turns to (-y, x, z): the normals turn with the mesh and do not move.
        let mut copy = moved(&of, &m);
        copy.normals = vec![
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
        ];
        assert!(mesh_is_placed_copy(&of, &copy, &m));
        // The same vertices and triangles shaded another way are another mesh.
        let mut smooth = copy.clone();
        smooth.normals[1] = Vec3::new(0.0, 0.6, 0.8);
        assert!(!mesh_is_placed_copy(&of, &smooth, &m));
        let mut unturned = copy.clone();
        unturned.normals = of.normals.clone();
        assert!(!mesh_is_placed_copy(&of, &unturned, &m));
        let mut flat = copy.clone();
        flat.normals.clear();
        assert!(!mesh_is_placed_copy(&of, &flat, &m));
    }

    #[test]
    fn points_move_and_directions_only_turn() {
        let m = turned_and_moved([5.0, 6.0, 7.0]);
        assert_eq!(
            placed_points(&m, &[1.0, 0.0, 0.0, 0.0, 2.0, 3.0, 9.0]),
            [5.0, 7.0, 7.0, 3.0, 6.0, 10.0]
        );
        assert_eq!(
            placed_directions(&m, &[1.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
            [0.0, 1.0, 0.0, 0.0, 0.0, 1.0]
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
