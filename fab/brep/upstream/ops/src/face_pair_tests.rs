
    use super::*;

    #[test]
    fn a_cylinders_side_directions_and_range_through_ops() {
        // Axis z: at (10, 0, 5) a normal +x is an outside, -x a bore.
        let (o, z) = ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        assert!(material_toward_axis(o, z, [10.0, 0.0, 5.0], [1.0, 0.0, 0.0]).unwrap());
        assert!(!material_toward_axis(o, z, [10.0, 0.0, 5.0], [-1.0, 0.0, 0.0]).unwrap());
        assert!(material_toward_axis(o, z, [0.0, 0.0, 5.0], [1.0, 0.0, 0.0]).is_err());
        // At (10, 0, 0) on the radius-10 cylinder about z, an edge along +y: the face's tangent
        // plane there is spanned by z and y (both at right angles to the radial +x).
        assert_eq!(
            round_directions([0.0, 0.0, 2.0], [0.0, 3.0, 0.0]).unwrap(),
            vec![
                [0.0, 0.0, 1.0],
                [0.0, 0.0, -1.0],
                [0.0, 1.0, 0.0],
                [0.0, -1.0, 0.0]
            ]
        );
        assert!(round_directions([0.0; 3], [0.0, 1.0, 0.0]).is_err());
        // b from z = 50 downward: its 10..30 is a's 20..40.
        let a = CylinderFace {
            axis_point: o,
            axis: z,
            radius: 10.0,
            material_toward_axis: true,
        };
        let b = CylinderFace {
            axis_point: [0.0, 0.0, 50.0],
            axis: [0.0, 0.0, -1.0],
            radius: 8.0,
            material_toward_axis: false,
        };
        assert_eq!(axial_range_in(&a, &b, [10.0, 30.0]).unwrap(), [20.0, 40.0]);
        assert!(axial_range_in(&a, &b, [f64::NAN, 30.0]).is_err());
    }

    #[test]
    fn a_tube_wall_pairs_through_ops() {
        let outer = CylinderFace {
            axis_point: [0.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            radius: 10.0,
            material_toward_axis: true,
        };
        let bore = CylinderFace {
            axis_point: [0.0, 0.0, 9.0],
            axis: [0.0, 0.0, 2.0],
            radius: 8.0,
            material_toward_axis: false,
        };
        let pair = facing_cylinders(&outer, &bore).unwrap().unwrap();
        assert!(
            (pair.thickness - 2.0).abs() < 1e-12 && (pair.mid_radius - 9.0).abs() < 1e-12,
            "{pair:?}"
        );
        let air = CylinderFace {
            radius: 12.0,
            ..bore
        };
        assert_eq!(facing_cylinders(&outer, &air).unwrap(), None);
        let bad = CylinderFace {
            radius: f64::NAN,
            ..bore
        };
        assert!(facing_cylinders(&outer, &bad).is_err());
    }

    fn at(p: [f64; 3], n: [f64; 3]) -> OutwardPlane {
        OutwardPlane {
            point: p,
            outward: n,
        }
    }

    #[test]
    fn a_plates_faces_pair_through_ops() {
        let top = at([0.0, 0.0, 2.0], [0.0, 0.0, 1.0]);
        let bottom = at([5.0, -3.0, 0.0], [0.0, 0.0, -1.0]);
        let pair = facing_planes(&top, &bottom).unwrap().unwrap();
        assert!((pair.thickness - 2.0).abs() < 1e-12, "{pair:?}");
        assert!((pair.mid_point[2] - 1.0).abs() < 1e-12, "{pair:?}");
        assert!((pair.toward_first[2] - 1.0).abs() < 1e-12, "{pair:?}");
    }

    #[test]
    fn air_between_is_no_pair_and_nonsense_is_refused() {
        let low = at([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let high = at([0.0, 0.0, 2.0], [0.0, 0.0, -1.0]);
        assert_eq!(facing_planes(&low, &high).unwrap(), None);
        assert!(facing_planes(&low, &at([f64::NAN, 0.0, 0.0], [0.0, 0.0, -1.0])).is_err());
        assert!(facing_planes(&low, &at([0.0, 0.0, 0.0], [0.0, 0.0, 0.0])).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
