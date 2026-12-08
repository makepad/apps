
    use super::*;

    #[test]
    fn a_discarded_vertex_does_not_extend_the_weld_radius() {
        let pts = [[0., 0., 0.], [0.8, 0., 0.], [1.6, 0., 0.], [0., 3., 0.]];
        let (points, faces) = weld(&pts, &[[1, 2, 3], [0, 1, 3]], 1.).unwrap();
        assert_eq!(points, [pts[0], pts[2], pts[3]]);
        assert_eq!(faces, [[0, 1, 2]]);
        assert_eq!(weld(&pts, &[[0, 1, 4]], 1.), Err(Refusal::Invalid));
    }

    #[test]
    fn a_tube_is_closed_and_follows_its_path_round_a_bend() {
        // Straight: the polygon's area times the length, whichever way it runs.
        let area = |sides: u32, radius: f64| {
            0.5 * f64::from(sides)
                * radius
                * radius
                * det::sin(std::f64::consts::TAU / f64::from(sides))
        };
        for end in [
            [0.0_f64, 0.0, 1000.0],
            [1000.0, 0.0, 0.0],
            [300.0, -400.0, 1200.0],
        ] {
            let length = Vec3::from(end).length();
            let straight = Mesh::tube(&[[0.0; 3], end], 4.0, 8);
            assert!(straight.is_closed());
            assert!(
                (straight.volume_mm3() - area(8, 4.0) * length).abs() < 1e-6,
                "closed and outward towards {end:?}"
            );
        }
        // Bent at a right angle: both legs keep their radius, and the bar reaches both ends.
        let bent = Mesh::tube(&[[0.0; 3], [0.0, 0.0, 500.0], [300.0, 0.0, 500.0]], 4.0, 8);
        let (low, high) = bent.bounds().unwrap();
        assert!(low[2].abs() < 1e-9 && (high[0] - 300.0).abs() < 1e-9);
        assert!(
            (high[1] - low[1] - 8.0).abs() < 1.0,
            "a bar 8 mm across: {}",
            high[1] - low[1]
        );
        // Mitred, the legs lose nothing at the corner.
        assert!(
            (bent.volume_mm3() - area(8, 4.0) * 800.0).abs() < 1e-6,
            "{}",
            bent.volume_mm3()
        );
        // Hollow, the bore is taken out and the ends become rings.
        let hollow = Mesh::hollow_tube(&[[0.0; 3], [0.0, 0.0, 1000.0]], 4.0, 3.0, 8).unwrap();
        assert!(hollow.is_closed());
        assert!((hollow.volume_mm3() - (area(8, 4.0) - area(8, 3.0)) * 1000.0).abs() < 1e-6);
        assert_eq!(
            Mesh::hollow_tube(&[[0.0; 3], [0.0, 0.0, 1.0]], 4.0, 4.0, 8),
            None
        );
    }

    #[test]
    fn a_long_thin_tetrahedron_keeps_its_moment_about_its_long_axis() {
        let length = 1e9;
        let base = Vec3::new(100_000.0, -200_000.0, 50_000.0);
        let points = [
            base,
            base + Vec3::new(length, 0.0, 0.0),
            base + Vec3::new(0.0, 4.0, 0.0),
            base + Vec3::new(0.0, 0.0, 6.0),
        ]
        .map(Vec3::to_array);
        let triangles = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
        let m = closed_mesh_mass_properties(&points, &triangles).unwrap();
        // Ixx = mass · (Var(y) + Var(z)) for a uniform right tetrahedron.
        let expected = (length * 4.0 * 6.0 / 6.0) * 3.0 * (16.0 + 36.0) / 80.0;
        assert!((m.inertia[0][0] - expected).abs() < expected * 1e-12);
    }

    #[test]
    fn measures_skip_triangles_that_name_missing_corners() {
        let mut mesh = Mesh::new(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![[0, 1, 2], [0, 1, 9]],
        );
        assert!((mesh.area_mm2() - 0.5).abs() < 1e-12);
        assert!(!mesh.is_closed());
        mesh.turn_inside_out();
        assert_eq!(mesh.triangles(), [[0, 2, 1], [0, 9, 1]]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
