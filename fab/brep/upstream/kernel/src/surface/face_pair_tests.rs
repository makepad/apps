
    use super::*;
    use crate::kernel::KernelOptions;

    fn kernel() -> Kernel {
        Kernel::new(&KernelOptions::default())
    }

    fn plane(p: [f64; 3], n: [f64; 3]) -> OutwardPlane {
        OutwardPlane {
            point: Vec3::new(p[0], p[1], p[2]),
            outward: Vec3::new(n[0], n[1], n[2]),
        }
    }

    #[test]
    fn a_plates_two_faces_are_its_thickness_apart_with_the_mid_plane_between() {
        // A plate 2 thick: top at z = 2 facing up, bottom at z = 0 facing down. The points need
        // not be above one another.
        let top = plane([0.0, 0.0, 2.0], [0.0, 0.0, 1.0]);
        let bottom = plane([5.0, -3.0, 0.0], [0.0, 0.0, -1.0]);
        let pair = facing_planes(&kernel(), &top, &bottom).unwrap().unwrap();
        assert!((pair.thickness - 2.0).abs() < 1e-12, "{pair:?}");
        assert!((pair.mid_point.z - 1.0).abs() < 1e-12, "{pair:?}");
        assert!((pair.toward_first.z - 1.0).abs() < 1e-12);
        // The other way round: the same wall, the mid plane at the same place.
        let back = facing_planes(&kernel(), &bottom, &top).unwrap().unwrap();
        assert!((back.thickness - 2.0).abs() < 1e-12);
        assert!((back.mid_point.z - 1.0).abs() < 1e-12);
        assert!((back.toward_first.z + 1.0).abs() < 1e-12);
    }

    #[test]
    fn the_answer_does_not_depend_on_the_normals_length_or_the_frame() {
        // A wall 3 thick across the diagonal (1, 1, 0)/sqrt 2, normals not unit.
        let s = 0.5_f64.sqrt();
        let a = plane([3.0 * s, 3.0 * s, 0.0], [10.0 * s, 10.0 * s, 0.0]);
        let b = plane([0.0, 0.0, 7.0], [-s, -s, 0.0]);
        let pair = facing_planes(&kernel(), &a, &b).unwrap().unwrap();
        assert!((pair.thickness - 3.0).abs() < 1e-12, "{pair:?}");
        let mid_distance = pair.mid_point.dot(Vec3::new(s, s, 0.0));
        assert!((mid_distance - 1.5).abs() < 1e-12, "{pair:?}");
    }

    #[test]
    fn planes_that_bound_air_or_nothing_do_not_pair() {
        let k = kernel();
        // Normals pointing toward each other: a gap, not a wall.
        let low = plane([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let high = plane([0.0, 0.0, 2.0], [0.0, 0.0, -1.0]);
        assert_eq!(facing_planes(&k, &low, &high).unwrap(), None);
        // Opposite and at the same place: nothing between them.
        let same_a = plane([0.0, 0.0, 1.0], [0.0, 0.0, 1.0]);
        let same_b = plane([4.0, 4.0, 1.0], [0.0, 0.0, -1.0]);
        assert_eq!(facing_planes(&k, &same_a, &same_b).unwrap(), None);
        // Just past the zone tolerance apart pairs; at it does not.
        let zone = k.tolerances.zone_tol_3d;
        let thin = plane([0.0, 0.0, 2.0 * zone], [0.0, 0.0, 1.0]);
        let floor = plane([0.0, 0.0, 0.0], [0.0, 0.0, -1.0]);
        assert!(facing_planes(&k, &thin, &floor).unwrap().is_some());
        let at_zone = plane([0.0, 0.0, zone], [0.0, 0.0, 1.0]);
        assert_eq!(facing_planes(&k, &at_zone, &floor).unwrap(), None);
    }

    #[test]
    fn a_tilt_within_the_angular_tolerance_pairs_and_one_past_it_does_not() {
        let k = kernel();
        let top = plane([0.0, 0.0, 2.0], [0.0, 0.0, 1.0]);
        let tilted = |deg: f64| {
            let t = deg.to_radians();
            plane([0.0, 0.0, 0.0], [det::sin(t), 0.0, -det::cos(t)])
        };
        // The tolerance is 0.5 degrees.
        assert!(facing_planes(&k, &top, &tilted(0.4)).unwrap().is_some());
        assert_eq!(facing_planes(&k, &top, &tilted(0.6)).unwrap(), None);
        // Along the same normals (not opposite) never pairs.
        assert_eq!(
            facing_planes(&k, &top, &plane([0.0, 0.0, 0.0], [0.0, 0.0, 1.0])).unwrap(),
            None
        );
        // Perpendicular walls (a rim and a face) never pair.
        assert_eq!(
            facing_planes(&k, &top, &plane([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])).unwrap(),
            None
        );
    }

    #[test]
    fn a_tilted_second_plane_gives_one_thickness_whichever_point_represents_it() {
        // `a` is z = 2 facing up; `b` passes through the origin with normal (sin t, 0, -cos t),
        // t = 0.4 degrees (within the tolerance). The normal line through (0, 0, 2) is the z axis,
        // which meets `b` at the origin: thickness 2, mid point (0, 0, 1). The point
        // (1000, 0, 1000 tan t) is on `b` too, (1000 sin t - 1000 tan t cos t = 0), and must give
        // the same answer.
        let k = kernel();
        let t = 0.4_f64.to_radians();
        let top = plane([0.0, 0.0, 2.0], [0.0, 0.0, 1.0]);
        let n = [det::sin(t), 0.0, -det::cos(t)];
        for p in [[0.0, 0.0, 0.0], [1000.0, 0.0, 1000.0 * det::tan(t)]] {
            let pair = facing_planes(&k, &top, &plane(p, n)).unwrap().unwrap();
            assert!((pair.thickness - 2.0).abs() < 1e-9, "{p:?}: {pair:?}");
            assert!(
                (pair.mid_point - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-9,
                "{pair:?}"
            );
        }
    }

    #[test]
    fn hostile_input_is_refused_not_answered() {
        let k = kernel();
        let good = plane([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        for bad in [
            plane([f64::NAN, 0.0, 0.0], [0.0, 0.0, -1.0]),
            plane([0.0, f64::INFINITY, 0.0], [0.0, 0.0, -1.0]),
            plane([0.0, 0.0, 0.0], [0.0, f64::NAN, -1.0]),
            plane([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
        ] {
            assert!(facing_planes(&k, &good, &bad).is_err(), "{bad:?}");
            assert!(facing_planes(&k, &bad, &good).is_err(), "{bad:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
