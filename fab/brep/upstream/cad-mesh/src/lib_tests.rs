
    use super::*;

    const LIMITS: MeshBufferLimits = MeshBufferLimits {
        positions: 3,
        triangles: 1,
        edges: 2,
        stations: 3,
        faces: 8,
        unowned_face: None,
    };

    fn fixture() -> Mesh {
        Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            normals: vec![Vec3::Z; 3],
            triangles: vec![[0, 1, 2]],
            tri_face: vec![7],
            edges: vec![vec![Vec3::ZERO, Vec3::X], vec![Vec3::Y]],
            seams: vec![true],
            smooth_edges: vec![false, true],
            sharp_edges: vec![true],
            edge_faces: vec![vec![6, 7], vec![7]],
            ..Mesh::default()
        }
    }

    /// The heap a mesh holds is every list's capacity times its item's size, and each edge's
    /// polyline and face list on top: the fixture's 3 positions and 3 normals (24 bytes each),
    /// one triangle (12) and its face (4), two edge polylines (3 points) and their two face lists
    /// (3 labels), and 4 edge flags.
    #[test]
    fn heap_bytes_counts_every_list_by_its_capacity() {
        let mesh = fixture();
        let polyline = size_of::<Vec<Vec3>>();
        let labels = size_of::<Vec<u32>>();
        let expected = 6 * 24 + 12 + 4 + (2 * polyline + 3 * 24) + (2 * labels + 3 * 4) + 4;
        assert_eq!(mesh.heap_bytes(), expected);
        let mut roomy = mesh.clone();
        roomy.positions.reserve_exact(100);
        assert_eq!(
            roomy.heap_bytes(),
            expected + (roomy.positions.capacity() - 3) * 24,
            "spare capacity is held too"
        );
        assert_eq!(Mesh::default().heap_bytes(), 0);
    }

    /// A side two triangles share is listed once, though each triangle has corners of its own
    /// (as a mesh body's display mesh does), and a side of no length is left out.
    #[test]
    fn triangle_sides_lists_each_side_once() {
        let (a, b, c, d) = (Vec3::ZERO, Vec3::X, Vec3::new(1.0, 1.0, 0.0), Vec3::Y);
        let mesh = Mesh {
            positions: vec![a, b, c, a, c, d, a, a, b],
            triangles: vec![[0, 1, 2], [3, 4, 5], [6, 7, 8], [0, 1, 99]],
            ..Mesh::default()
        };
        let sides = mesh.triangle_sides();
        assert_eq!(
            sides.len(),
            5,
            "the square's four sides and its diagonal: {sides:?}"
        );
        assert!(
            sides.iter().any(|s| *s == [c, a] || *s == [a, c]),
            "the shared diagonal"
        );
    }

    #[test]
    fn display_buffer_limits_check_each_count_and_preserve_optional_metadata() {
        let mesh = fixture();
        assert!(mesh.buffers_within(LIMITS));
        for limits in [
            MeshBufferLimits {
                positions: 2,
                ..LIMITS
            },
            MeshBufferLimits {
                triangles: 0,
                ..LIMITS
            },
            MeshBufferLimits { edges: 1, ..LIMITS },
            MeshBufferLimits {
                stations: 2,
                ..LIMITS
            },
            MeshBufferLimits { faces: 7, ..LIMITS },
        ] {
            assert!(!mesh.buffers_within(limits));
        }
        let mut optional = mesh.clone();
        optional.seams.clear();
        optional.smooth_edges.clear();
        optional.sharp_edges.clear();
        optional.edge_faces.clear();
        assert!(optional.buffers_within(LIMITS));
        assert!(Mesh::default().buffers_within(MeshBufferLimits {
            positions: 0,
            triangles: 0,
            edges: 0,
            stations: 0,
            faces: 0,
            unowned_face: None
        }));
        optional.triangles[0] = [0, 0, 0];
        assert!(
            optional.buffers_within(LIMITS),
            "geometric regularity is not a buffer property"
        );
    }

    #[test]
    fn display_buffer_limits_refuse_nonfinite_indices_and_malformed_metadata() {
        for defect in 0..13 {
            let mut mesh = fixture();
            match defect {
                0 => mesh.positions[1].x = f64::NAN,
                1 => mesh.normals[1].y = f64::INFINITY,
                2 => mesh.edges[0][1].z = f64::NEG_INFINITY,
                3 => {
                    mesh.normals.pop();
                }
                4 => mesh.triangles[0][2] = 3,
                5 => {
                    mesh.tri_face.clear();
                }
                6 => mesh.tri_face[0] = 8,
                7 => mesh.seams.extend([false, false]),
                8 => mesh.smooth_edges.push(false),
                9 => mesh.sharp_edges.extend([false, false]),
                10 => mesh.edge_faces.push(vec![]),
                11 => mesh.edge_faces[0].push(6),
                _ => mesh.edge_faces[0][1] = 8,
            }
            assert!(!mesh.buffers_within(LIMITS), "defect {defect}");
        }
    }

    #[test]
    fn display_buffer_limits_require_explicit_whole_surface_label_permission() {
        let mut mesh = fixture();
        mesh.tri_face[0] = u32::MAX;
        mesh.edge_faces[0][1] = u32::MAX;
        assert!(!mesh.buffers_within(LIMITS));
        let permitted = MeshBufferLimits {
            unowned_face: Some(u32::MAX),
            ..LIMITS
        };
        assert!(mesh.buffers_within(permitted));
        mesh.tri_face[0] = 8;
        assert!(!mesh.buffers_within(permitted));
        mesh.tri_face[0] = u32::MAX;
        mesh.edge_faces[0][1] = 8;
        assert!(!mesh.buffers_within(permitted));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
