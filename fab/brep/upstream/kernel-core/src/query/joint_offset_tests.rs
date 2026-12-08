
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-12
    }

    #[test]
    fn a_plane_square_to_z_offsets_along_world_x_and_y() {
        for n in [Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, -3.0)] {
            let [u, v] = offset_axes(n).unwrap();
            assert!(
                close(u, Vec3::new(1.0, 0.0, 0.0)) && close(v, Vec3::new(0.0, 1.0, 0.0)),
                "{u:?} {v:?}"
            );
        }
    }

    #[test]
    fn a_plane_facing_x_or_y_takes_world_z_for_that_axis() {
        let [u, v] = offset_axes(Vec3::new(1.0, 0.0, 0.0)).unwrap();
        assert!(close(u, Vec3::new(0.0, 0.0, 1.0)) && close(v, Vec3::new(0.0, 1.0, 0.0)));
        let [u, v] = offset_axes(Vec3::new(0.0, -1.0, 0.0)).unwrap();
        assert!(close(u, Vec3::new(1.0, 0.0, 0.0)) && close(v, Vec3::new(0.0, 0.0, 1.0)));
    }

    #[test]
    fn a_tilted_plane_offsets_along_unit_axes_in_the_plane() {
        let n = Vec3::new(0.3, -0.4, 0.8);
        let [u, v] = offset_axes(n).unwrap();
        let n = n.unitize().unwrap();
        for w in [u, v] {
            assert!(
                w.dot(n).abs() < 1e-12 && (w.length() - 1.0).abs() < 1e-12,
                "{w:?}"
            );
        }
        // World X and Y laid onto the plane: each keeps its own sense.
        assert!(u.x > 0.0 && v.y > 0.0);
    }

    #[test]
    fn a_normal_that_is_not_a_direction_is_refused() {
        assert!(offset_axes(Vec3::new(0.0, 0.0, 0.0)).is_err());
        assert!(offset_axes(Vec3::new(f64::NAN, 0.0, 1.0)).is_err());
    }

    #[test]
    fn the_map_takes_shown_offsets_onto_the_frame() {
        // A face pointing up whose frame x is world +Y (y is then -X): world X is the joint's y,
        // world Y is minus its x.
        let up = [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [5.0, 6.0, 7.0, 1.0],
        ];
        assert_eq!(offset_map(&up, 1.0).unwrap(), [[-0.0, -1.0], [1.0, -0.0]]);
        // Side A as Component 2 goes the other way.
        assert_eq!(offset_map(&up, -1.0).unwrap(), [[0.0, 1.0], [-1.0, 0.0]]);
        // A frame turned 45 degrees about Z mixes the two.
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let turned = [
            [h, h, 0.0, 0.0],
            [-h, h, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let m = offset_map(&turned, 1.0).unwrap();
        for (got, want) in m.iter().flatten().zip([-h, -h, h, -h]) {
            assert!((got - want).abs() < 1e-12, "{m:?}");
        }
        assert!(offset_map(&[[f64::NAN; 4]; 4], 1.0).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
