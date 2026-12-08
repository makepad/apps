
    use super::*;

    #[test]
    fn placement_composes_and_transforms() {
        let parent = Placement {
            origin: [100., 0., 3000.],
            x_axis: [0., 1., 0.],
            ..Placement::default()
        };
        let child = Placement {
            origin: [2., 3., 4.],
            ..Placement::default()
        };
        let placed = Placement::compose(&parent, &child);
        assert_eq!(placed.origin, [97., 2., 3004.]);
        assert_eq!(placed.transform_point([1., 2., 3.]), [95., 3., 3007.]);
        assert_eq!(placed.transform_dir([1., 2., 3.]), [-2., 1., 3.]);
    }

    #[test]
    fn oblique_sweep_has_placed_bounds_and_perpendicular_height() {
        let frame = Placement {
            origin: [100., 200., 300.],
            x_axis: [0., 1., 0.],
            ..Placement::default()
        };
        let profile = ProfileExtrusion {
            profile: &[[0., 0.], [10., 0.], [10., 6.], [0., 6.]],
            holes: &[vec![[1., 1.], [1., 3.], [4., 3.], [4., 1.]]],
            analytic_rings: &[],
            direction: [3., 0., -4.],
            depth_mm: 10.,
            placement: &frame,
        };
        let bounds = profile.bounds().unwrap();
        assert_eq!(bounds, ([94., 200., 292.], [100., 216., 300.]));
        assert_eq!(profile.volume_mm3(), 432.);
        assert!(!boxes_overlap(
            bounds,
            ([100., 202., 294.], [102., 209., 299.]),
            1e-6
        ));
        assert!(boxes_overlap(
            bounds,
            ([99., 202., 294.], [102., 209., 299.]),
            1e-6
        ));
    }

    #[test]
    fn an_extrusion_with_a_hole_meshes_to_its_own_volume() {
        // An L-shaped (concave) outline with a square hole, swept up and down.
        let outline = [
            [0.0, 0.0],
            [400.0, 0.0],
            [400.0, 100.0],
            [100.0, 100.0],
            [100.0, 300.0],
            [0.0, 300.0],
        ];
        let holes = [vec![[20.0, 20.0], [60.0, 20.0], [60.0, 60.0], [20.0, 60.0]]];
        let frame = Placement {
            origin: [10.0, 20.0, 30.0],
            ..Placement::default()
        };
        for direction in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            let extrusion = ProfileExtrusion {
                profile: &outline,
                holes: &holes,
                analytic_rings: &[],
                depth_mm: 50.0,
                direction,
                placement: &frame,
            };
            let expected = (400.0 * 100.0 + 100.0 * 200.0 - 40.0 * 40.0) * 50.0;
            assert!((extrusion.volume_mm3() - expected).abs() < 1e-6);
            let mesh = extrusion.to_mesh();
            assert!(mesh.is_closed());
            assert!(
                (mesh.volume_mm3() - expected).abs() < 1e-6,
                "closed and outward"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
