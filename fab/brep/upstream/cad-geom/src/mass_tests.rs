
    use super::{closed_mesh_mass_properties, closed_surface_volume};

    /// The unit cube from (1, 2, 3), as twelve outward triangles.
    fn cube() -> ([[f64; 3]; 8], [[u32; 3]; 12]) {
        let points = [0, 1, 2, 3, 4, 5, 6, 7].map(|i| {
            [
                1.0 + f64::from(i & 1),
                2.0 + f64::from((i >> 1) & 1),
                3.0 + f64::from((i >> 2) & 1),
            ]
        });
        let triangles = [
            [0, 2, 1],
            [1, 2, 3],
            [4, 5, 6],
            [5, 7, 6],
            [0, 1, 4],
            [1, 5, 4],
            [2, 6, 3],
            [3, 6, 7],
            [0, 4, 2],
            [2, 4, 6],
            [1, 3, 5],
            [3, 7, 5],
        ];
        (points, triangles)
    }

    #[test]
    fn a_unit_cube_has_unit_volume_its_centre_and_a_sixth_on_the_diagonal() {
        let (points, triangles) = cube();
        let m = closed_mesh_mass_properties(&points, &triangles).unwrap();
        assert!((m.volume - 1.0).abs() < 1e-12);
        for (c, want) in m.centroid.iter().zip([1.5, 2.5, 3.5]) {
            assert!((c - want).abs() < 1e-12);
        }
        for (i, row) in m.inertia.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                let want = if i == j { 1.0 / 6.0 } else { 0.0 };
                assert!((v - want).abs() < 1e-12, "inertia[{i}][{j}] = {v}");
            }
        }
    }

    /// The unit cube a million millimetres out, each triangle with corners of its own: closed by
    /// position, so volume 1 and the cube's centre. Turned inside out, volume -1.
    #[test]
    fn a_far_unwelded_cube_has_its_signed_volume_and_centre() {
        let (points, triangles) = cube();
        let points: Vec<[f64; 3]> = triangles
            .iter()
            .flatten()
            .map(|&i| points[i as usize].map(|v| v + 1e6))
            .collect();
        let corners: Vec<[u32; 3]> = (0..12).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect();
        let (volume, centroid) = closed_surface_volume(&points, &corners).unwrap();
        assert!((volume - 1.0).abs() < 1e-9, "{volume}");
        for (c, want) in centroid.unwrap().iter().zip([1.5, 2.5, 3.5]) {
            assert!((c - 1e6 - want).abs() < 1e-6, "{c}");
        }
        let inward: Vec<[u32; 3]> = corners.iter().map(|&[a, b, c]| [a, c, b]).collect();
        let (volume, _) = closed_surface_volume(&points, &inward).unwrap();
        assert!((volume + 1.0).abs() < 1e-9, "{volume}");
        assert_eq!(closed_surface_volume(&points, &corners[1..]), None);
        assert_eq!(closed_surface_volume(&points, &[]), None);
    }

    #[test]
    fn an_open_or_repeated_edge_mesh_has_none() {
        let (points, triangles) = cube();
        assert_eq!(closed_mesh_mass_properties(&points, &triangles[1..]), None);
        let doubled = [triangles[0], triangles[0]];
        assert_eq!(closed_mesh_mass_properties(&points, &doubled), None);
        assert_eq!(closed_mesh_mass_properties(&points, &[[0, 1, 99]]), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
