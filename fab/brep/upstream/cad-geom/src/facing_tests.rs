
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn directions_past_a_right_angle_are_opposed() {
        let x = v(1.0, 0.0, 0.0);
        assert!(opposed(x, v(-1.0, 0.0, 0.0)) && opposed(x, v(-0.1, 5.0, 0.0)));
        assert!(!opposed(x, x) && !opposed(x, v(0.0, 1.0, 0.0)) && !opposed(x, v(0.1, 5.0, 0.0)));
    }

    #[test]
    fn each_core_gives_its_nearest_point() {
        let z = UnitVec3::Z;
        assert_eq!(
            Core::Point(v(1.0, 2.0, 3.0)).nearest(v(9.0, 9.0, 9.0)),
            Some(v(1.0, 2.0, 3.0))
        );
        let line = Core::Line {
            origin: v(1.0, 2.0, 3.0),
            axis: z,
        };
        assert_eq!(line.nearest(v(4.0, 6.0, 10.0)), Some(v(1.0, 2.0, 10.0)));
        // On the line itself: the point is its own nearest.
        assert_eq!(line.nearest(v(1.0, 2.0, -5.0)), Some(v(1.0, 2.0, -5.0)));
        let plane = Core::Plane {
            point: v(0.0, 0.0, -100.0),
            normal: z,
        };
        assert_eq!(plane.nearest(v(4.0, 6.0, 10.0)), Some(v(4.0, 6.0, -100.0)));
        let ring = Core::Ring {
            center: v(0.0, 0.0, 1.0),
            axis: z,
            radius: 10.0,
        };
        // (3, 4) is 5 from the axis: the ring's point on that side is (6, 8).
        let near = ring.nearest(v(3.0, 4.0, 7.0)).unwrap();
        assert!(near.dist(v(6.0, 8.0, 1.0)) < 1e-12, "{near:?}");
        assert_eq!(ring.nearest(v(0.0, 0.0, 7.0)), None);
    }

    #[test]
    fn the_way_round_turns_where_the_features_cross() {
        let gap = v(0.0, 0.0, 0.5);
        assert!(same_way_round(v(0.0, 0.0, 1.0), v(0.1, 0.0, 0.0), gap));
        assert!(!same_way_round(v(0.0, 0.0, -1.0), v(0.1, 0.0, 0.0), gap));
        assert!(!same_way_round(v(1.0, 1.0, 1.0), v(1.0, 1.0, 1.0), gap));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
