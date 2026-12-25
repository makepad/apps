
    use super::*;
    use crate::kernel::KernelOptions;

    fn kernel() -> Kernel {
        Kernel::new(&KernelOptions::default())
    }

    fn cylinder(point: [f64; 3], axis: [f64; 3], radius: f64, toward: bool) -> CylinderFace {
        CylinderFace {
            axis_point: Vec3::new(point[0], point[1], point[2]),
            axis: Vec3::new(axis[0], axis[1], axis[2]),
            radius,
            material_toward_axis: toward,
        }
    }

    #[test]
    fn a_tubes_two_faces_are_its_wall_apart_with_the_mid_cylinder_between() {
        // A tube of outer radius 10 and inner radius 8 about the z axis: wall 2, mid radius 9.
        let outer = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 10.0, true);
        let bore = cylinder([0.0, 0.0, 50.0], [0.0, 0.0, -3.0], 8.0, false);
        let pair = facing_cylinders(&kernel(), &outer, &bore).unwrap().unwrap();
        assert!((pair.thickness - 2.0).abs() < 1e-12, "{pair:?}");
        assert!((pair.mid_radius - 9.0).abs() < 1e-12, "{pair:?}");
        // The other way round: the same wall and mid radius.
        let back = facing_cylinders(&kernel(), &bore, &outer).unwrap().unwrap();
        assert!((back.thickness - 2.0).abs() < 1e-12);
        assert!((back.mid_radius - 9.0).abs() < 1e-12);
    }

    #[test]
    fn a_rounded_bend_pairs_its_inside_and_outside_radii() {
        // A 2 mm sheet bent on an inside radius of 3 about an axis along x through (0, 5, 5):
        // outside radius 5, mid radius 4.
        let outside = cylinder([0.0, 5.0, 5.0], [1.0, 0.0, 0.0], 5.0, true);
        let inside = cylinder([7.0, 5.0, 5.0], [1.0, 0.0, 0.0], 3.0, false);
        let pair = facing_cylinders(&kernel(), &outside, &inside)
            .unwrap()
            .unwrap();
        assert!(
            (pair.thickness - 2.0).abs() < 1e-12 && (pair.mid_radius - 4.0).abs() < 1e-12,
            "{pair:?}"
        );
    }

    #[test]
    fn cylinders_that_are_not_a_wall_do_not_pair() {
        let k = kernel();
        let outer = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 10.0, true);
        // Another axis: offset, or tilted past the tolerance, or crossing.
        let offset = cylinder([0.5, 0.0, 0.0], [0.0, 0.0, 1.0], 8.0, false);
        assert_eq!(facing_cylinders(&k, &outer, &offset).unwrap(), None);
        let tilted = cylinder([0.0, 0.0, 0.0], [0.02, 0.0, 1.0], 8.0, false);
        assert_eq!(facing_cylinders(&k, &outer, &tilted).unwrap(), None);
        let across = cylinder([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 8.0, false);
        assert_eq!(facing_cylinders(&k, &outer, &across).unwrap(), None);
        // The material lies the same way on both: two outsides, two bores.
        let outside_too = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 8.0, true);
        assert_eq!(facing_cylinders(&k, &outer, &outside_too).unwrap(), None);
        let bore = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 12.0, false);
        let bore_too = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 8.0, false);
        assert_eq!(facing_cylinders(&k, &bore, &bore_too).unwrap(), None);
        // A bore wider than the outside: air between the faces, no wall.
        assert_eq!(facing_cylinders(&k, &outer, &bore).unwrap(), None);
        // The same radius: no wall.
        let same = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 10.0, false);
        assert_eq!(facing_cylinders(&k, &outer, &same).unwrap(), None);
    }

    #[test]
    fn a_tilted_second_axis_pairs_whichever_of_its_points_represents_it() {
        // b's axis runs along (0.004, 0, 1) (0.23 degrees, within the tolerance) through the
        // origin, a's axis point: it pairs as a wall 2 thick. (4, 0, 1000) = 1000 (0.004, 0, 1) is
        // on the same line and must give the same answer.
        let k = kernel();
        let outer = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 10.0, true);
        for p in [[0.0, 0.0, 0.0], [4.0, 0.0, 1000.0]] {
            let bore = cylinder(p, [0.004, 0.0, 1.0], 8.0, false);
            let pair = facing_cylinders(&k, &outer, &bore).unwrap().unwrap();
            assert!((pair.thickness - 2.0).abs() < 1e-12, "{p:?}: {pair:?}");
        }
    }

    #[test]
    fn hostile_input_is_refused_not_answered() {
        let k = kernel();
        let good = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 10.0, true);
        for bad in [
            cylinder([f64::NAN, 0.0, 0.0], [0.0, 0.0, 1.0], 8.0, false),
            cylinder([0.0, 0.0, 0.0], [0.0, f64::INFINITY, 1.0], 8.0, false),
            cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], 8.0, false),
            cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 0.0, false),
            cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], -3.0, false),
            cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], f64::NAN, false),
        ] {
            assert!(facing_cylinders(&k, &good, &bad).is_err(), "{bad:?}");
            assert!(facing_cylinders(&k, &bad, &good).is_err(), "{bad:?}");
        }
    }

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn the_material_side_follows_the_normal_against_the_radial_direction() {
        // Axis z through the origin. At (10, 0, 5) the direction away from the axis is +x: an
        // outward normal +x is a tube's outside (material toward the axis), -x a bore's.
        let (o, z) = (v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
        assert!(material_toward_axis(o, z, v(10.0, 0.0, 5.0), v(1.0, 0.0, 0.0)).unwrap());
        assert!(!material_toward_axis(o, z, v(10.0, 0.0, 5.0), v(-1.0, 0.0, 0.0)).unwrap());
        // The same axis given by another point on it and run the other way, any length: at
        // (0, -8, 7) away from the axis is -y, so a normal -y (any length) is an outside.
        let (o2, down) = (v(0.0, 0.0, 50.0), v(0.0, 0.0, -3.0));
        assert!(material_toward_axis(o2, down, v(0.0, -8.0, 7.0), v(0.0, -2.0, 0.0)).unwrap());
        assert!(!material_toward_axis(o2, down, v(0.0, -8.0, 7.0), v(0.0, 0.5, 0.0)).unwrap());
    }

    #[test]
    fn hostile_material_side_queries_are_refused() {
        let (o, z, p, n) = (
            v(0.0, 0.0, 0.0),
            v(0.0, 0.0, 1.0),
            v(10.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
        );
        let nan = v(f64::NAN, 0.0, 0.0);
        let zero = v(0.0, 0.0, 0.0);
        assert!(material_toward_axis(nan, z, p, n).is_err());
        assert!(material_toward_axis(o, z, p, v(0.0, f64::INFINITY, 0.0)).is_err());
        assert!(material_toward_axis(o, zero, p, n).is_err());
        assert!(material_toward_axis(o, z, p, zero).is_err());
        // A point on the axis has no direction away from it.
        assert!(material_toward_axis(o, z, v(0.0, 0.0, 9.0), n).is_err());
    }

    #[test]
    fn directions_round_the_axis_are_the_curves_direction_off_the_axis() {
        // Axis z (length 2), at (10, 0, 0) of the cylinder of radius 10, an edge running along +y
        // (the circle z = 0): the face's tangent plane there is spanned by z and y, so the four
        // are +z, -z, +y, -y; each is at right angles to the radial direction +x.
        let d = round_directions(v(0.0, 0.0, 2.0), v(0.0, 5.0, 0.0)).unwrap();
        assert_eq!(
            d,
            vec![
                v(0.0, 0.0, 1.0),
                v(0.0, 0.0, -1.0),
                v(0.0, 1.0, 0.0),
                v(0.0, -1.0, 0.0)
            ]
        );
        let radial = v(1.0, 0.0, 0.0);
        assert!(d.iter().all(|s| s.dot(radial) == 0.0), "{d:?}");
        // A helix through the same point, along (0, 3, 4): its part off the axis is (0, 3, 0).
        let h = round_directions(v(0.0, 0.0, 1.0), v(0.0, 3.0, 4.0)).unwrap();
        assert_eq!(h[2], v(0.0, 1.0, 0.0));
        assert_eq!(h[3], v(0.0, -1.0, 0.0));
        // The direction alone counts, not its length: along (0, M, M) with M = f64::MAX (its
        // length past f64::MAX) and along (0, 1e-200, 0) (its square under the smallest f64) both
        // head off the axis z, so both give +y and -y round it, as along (0, 1, 1) and (0, 1, 0) do.
        let huge = round_directions(v(0.0, 0.0, 1.0), v(0.0, f64::MAX, f64::MAX)).unwrap();
        assert_eq!(huge.len(), 4, "{huge:?}");
        assert!((huge[2] - v(0.0, 1.0, 0.0)).length() < 1e-15, "{huge:?}");
        let tiny = round_directions(v(0.0, 0.0, 1.0), v(0.0, 1e-200, 0.0)).unwrap();
        assert_eq!(tiny.len(), 4, "{tiny:?}");
        assert!((tiny[2] - v(0.0, 1.0, 0.0)).length() < 1e-15, "{tiny:?}");
        // An edge along the axis (a straight seam), or within a billionth of it, or no direction:
        // only the two along the axis.
        let z2 = vec![v(0.0, 0.0, 1.0), v(0.0, 0.0, -1.0)];
        assert_eq!(
            round_directions(v(0.0, 0.0, 1.0), v(0.0, 0.0, -4.0)).unwrap(),
            z2
        );
        assert_eq!(
            round_directions(v(0.0, 0.0, 1.0), v(1e-12, 0.0, 1.0)).unwrap(),
            z2
        );
        assert_eq!(
            round_directions(v(0.0, 0.0, 1.0), v(0.0, 0.0, 0.0)).unwrap(),
            z2
        );
        // Hostile: not finite, or no axis.
        assert!(round_directions(v(f64::NAN, 0.0, 1.0), v(0.0, 1.0, 0.0)).is_err());
        assert!(round_directions(v(0.0, 0.0, 1.0), v(0.0, f64::INFINITY, 0.0)).is_err());
        assert!(round_directions(v(0.0, 0.0, 0.0), v(0.0, 1.0, 0.0)).is_err());
    }

    #[test]
    fn steps_inside_a_round_wall_go_along_and_round_its_axis() {
        // Axis z (length 2). From (9, 0, 25), inside the wall of radii 8 and 10, the outer face's
        // nearest point is (10, 0, 25): across is +x (length 1). Round the axis is z × x = +y.
        let s = wall_steps(v(0.0, 0.0, 2.0), v(1.0, 0.0, 0.0)).unwrap();
        assert_eq!(
            s,
            [
                v(0.0, 0.0, 1.0),
                v(0.0, 0.0, -1.0),
                v(0.0, 1.0, 0.0),
                v(0.0, -1.0, 0.0)
            ]
        );
        // From (0, 9, 25), across +y (length 0.5): z × y = -x. Axis run down: -z × y = +x.
        let t = wall_steps(v(0.0, 0.0, 1.0), v(0.0, 0.5, 0.0)).unwrap();
        assert_eq!(t[2], v(-1.0, 0.0, 0.0));
        let down = wall_steps(v(0.0, 0.0, -1.0), v(0.0, 0.5, 0.0)).unwrap();
        assert_eq!(down[2], v(1.0, 0.0, 0.0));
        // Across a 45 degree diagonal (3, 3, 0): z × (3, 3, 0) = (-3, 3, 0), of length 3√2, so
        // round is (-1, 1, 0)/√2, at right angles to the axis and to across.
        let d = wall_steps(v(0.0, 0.0, 1.0), v(3.0, 3.0, 0.0)).unwrap();
        let h = core::f64::consts::FRAC_1_SQRT_2;
        assert!((d[2] - v(-h, h, 0.0)).length() < 1e-15, "{d:?}");
        // Across with a part along the axis: only its part off the axis turns round it.
        let tilted = wall_steps(v(0.0, 0.0, 1.0), v(1.0, 0.0, 7.0)).unwrap();
        assert_eq!(tilted[2], v(0.0, 1.0, 0.0));
        // Across along the axis, or within a billionth of it: no direction round it.
        assert!(wall_steps(v(0.0, 0.0, 1.0), v(0.0, 0.0, 3.0)).is_err());
        assert!(wall_steps(v(0.0, 0.0, 1.0), v(1e-10, 0.0, 0.0)).is_err());
        // Hostile: not finite, or no axis.
        assert!(wall_steps(v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)).is_err());
        assert!(wall_steps(v(f64::NAN, 0.0, 1.0), v(1.0, 0.0, 0.0)).is_err());
        assert!(wall_steps(v(0.0, 0.0, 1.0), v(f64::INFINITY, 0.0, 0.0)).is_err());
    }

    #[test]
    fn an_axial_range_reads_in_the_other_cylinders_coordinates() {
        let a = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 10.0, true);
        // b's axis point at z = 50 and its axis run down (length 3): its coordinate x is the
        // height 50 - x, so its range 10..30 is the heights 20..40 (low end first).
        let down = cylinder([0.0, 0.0, 50.0], [0.0, 0.0, -3.0], 8.0, false);
        assert_eq!(
            axial_range_in(&a, &down, [10.0, 30.0]).unwrap(),
            [20.0, 40.0]
        );
        // b's axis point at z = 5 (given off the line: only its height counts), the same way up:
        // 0..10 is 5..15.
        let up = cylinder([3.0, 4.0, 5.0], [0.0, 0.0, 1.0], 8.0, false);
        assert_eq!(axial_range_in(&a, &up, [0.0, 10.0]).unwrap(), [5.0, 15.0]);
        // Hostile: a range end or axis that is not finite, an axis of zero length.
        assert!(axial_range_in(&a, &up, [f64::NAN, 1.0]).is_err());
        assert!(axial_range_in(&a, &up, [0.0, f64::INFINITY]).is_err());
        let none = cylinder([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], 8.0, false);
        assert!(axial_range_in(&a, &none, [0.0, 1.0]).is_err());
        assert!(axial_range_in(&none, &a, [0.0, 1.0]).is_err());
        let nan = cylinder([f64::NAN, 0.0, 0.0], [0.0, 0.0, 1.0], 8.0, false);
        assert!(axial_range_in(&nan, &a, [0.0, 1.0]).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
