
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
        // From (9, 0, 5) inside the wall of radii 8 and 10 about z, across +x to the outside:
        // round the axis is z × x = +y.
        assert_eq!(
            wall_steps([0.0, 0.0, 2.0], [1.0, 0.0, 0.0]).unwrap(),
            vec![
                [0.0, 0.0, 1.0],
                [0.0, 0.0, -1.0],
                [0.0, 1.0, 0.0],
                [0.0, -1.0, 0.0]
            ]
        );
        assert!(wall_steps([0.0, 0.0, 1.0], [0.0, 0.0, 1.0]).is_err());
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
        let pair = facing_planes(&top, &bottom, [10.0; 2]).unwrap().unwrap();
        assert!((pair.thickness - 2.0).abs() < 1e-12, "{pair:?}");
        assert!((pair.mid_point[2] - 1.0).abs() < 1e-12, "{pair:?}");
        assert!((pair.toward_first[2] - 1.0).abs() < 1e-12, "{pair:?}");
    }

    #[test]
    fn air_between_is_no_pair_and_nonsense_is_refused() {
        let low = at([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let high = at([0.0, 0.0, 2.0], [0.0, 0.0, -1.0]);
        assert_eq!(facing_planes(&low, &high, [10.0; 2]).unwrap(), None);
        assert!(
            facing_planes(&low, &at([f64::NAN, 0.0, 0.0], [0.0, 0.0, -1.0]), [10.0; 2]).is_err()
        );
        assert!(facing_planes(&low, &at([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]), [10.0; 2]).is_err());
    }

    #[test]
    fn a_drafted_wall_pairs_through_ops() {
        // The bottom z = 0 facing down; the top through (0, 0, 2) facing up and back along x,
        // tilted 4 degrees about y: (-sin 4, 0, cos 4), sin 4 = 0.0697564737441253,
        // cos 4 = 0.9975640502598242 (literal: ops computes no geometry, not even in tests).
        let (s4, c4) = (0.069_756_473_744_125_3, 0.997_564_050_259_824_2);
        let top = at([0.0, 0.0, 2.0], [-s4, 0.0, c4]);
        let bottom = at([0.0, 0.0, 0.0], [0.0, 0.0, -1.0]);
        let d = drafted_planes(&top, &bottom, [10.0; 2]).unwrap().unwrap();
        assert!((d.draft_degrees - 4.0).abs() < 1e-9, "{d:?}");
        // At the origin the bisector's normal chord meets the bottom at 0 and the top a little
        // above 2: positive, about 2.
        let t = drafted_thickness(&top, &bottom, &[[0.0, 0.0, 1.0]]).unwrap();
        assert!(t[0] > 1.99 && t[0] < 2.01, "{t:?}");
        assert!(drafted_thickness(&top, &bottom, &[[f64::NAN, 0.0, 0.0]]).is_err());
        // Past the kernel's limit, refused before the batch is converted.
        let over = vec![[0.0, 0.0, 1.0]; solidcore::surface::mid_sheet::MAX_POINTS + 1];
        assert_eq!(
            drafted_thickness(&top, &bottom, &over),
            Err(crate::Error::Argument)
        );
        // Parallel: no draft, and no thickness to read.
        let flat_top = at([0.0, 0.0, 2.0], [0.0, 0.0, 1.0]);
        assert_eq!(drafted_planes(&flat_top, &bottom, [10.0; 2]).unwrap(), None);
        assert!(drafted_thickness(&flat_top, &bottom, &[[0.0, 0.0, 1.0]]).is_err());
        let moved = inset(&at([0.0, 0.0, 2.0], [0.0, 0.0, 4.0]), 0.5).unwrap();
        assert_eq!(moved, at([0.0, 0.0, 1.5], [0.0, 0.0, 1.0]));
        // The thickness grows 2 tan 2 = 0.0698416... mm per mm (literal), square to y, along
        // which the planes meet; moving that way from the origin's bisector point adds as much.
        let g = drafted_thickness_gradient(&top, &bottom).unwrap();
        let len = (g[0] * g[0] + g[1] * g[1] + g[2] * g[2]).abs();
        assert!(
            (len - 0.069_841_6_f64 * 0.069_841_6).abs() < 1e-8 && g[1].abs() < 1e-15,
            "{g:?}"
        );
        let along =
            drafted_thickness(&top, &bottom, &[[0.0, 0.0, 1.0], [g[0], g[1], 1.0 + g[2]]]).unwrap();
        assert!((along[1] - along[0] - len).abs() < 1e-9, "{along:?} {len}");
        assert!(drafted_thickness_gradient(&flat_top, &bottom).is_err());
        // The contact offset: 3 mm at 6 degrees (0.104719755 rad) over 2.
        let off = drafted_contact_offset(3.0, 6.0).unwrap();
        assert!(
            (off - 3.0 * 0.104_719_755_119_66 * 0.5).abs() < 1e-12,
            "{off}"
        );
        assert!(drafted_contact_offset(f64::NAN, 1.0).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
