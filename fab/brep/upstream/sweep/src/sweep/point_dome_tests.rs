
    use super::*;

    #[test]
    fn a_walls_net_lifts_each_point_into_the_apexs_plane() {
        let normal = Vec3::new(0.0, 0.0, 1.0);
        let apex = Point3::new(1.0, 2.0, 5.0);
        let points = [Point3::new(3.0, 0.0, 0.0), Point3::new(0.0, 4.0, 0.0)];
        let (net, weights) = dome_wall_net(&points, &[1.0, 0.5], normal, apex);
        assert_eq!(
            net,
            vec![
                points[0],
                Point3::new(3.0, 0.0, 5.0),
                apex,
                points[1],
                Point3::new(0.0, 4.0, 5.0),
                apex,
            ]
        );
        assert_eq!(
            weights,
            vec![1.0, FRAC_1_SQRT_2, 1.0, 0.5, 0.5 * FRAC_1_SQRT_2, 0.5]
        );
        // no weights: every point weighs 1
        assert_eq!(
            dome_wall_net(&points, &[], normal, apex).1[3..],
            [1.0, FRAC_1_SQRT_2, 1.0]
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
