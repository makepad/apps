
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn clearance_reads_the_side_the_normal_names() {
        let wall = LeanWall::Plane {
            point: v(0.0, 0.0, 0.0),
            normal: v(0.0, 1.0, 0.0),
        };
        assert_eq!(wall.clearance(v(0.0, 2.0, 0.0)), 2.0);
        assert_eq!(wall.clearance(v(0.0, -1.0, 5.0)), -1.0);
        assert_eq!(wall.clearance(v(7.0, 0.0, 0.0)), 0.0);
    }

    #[test]
    fn a_direction_slid_off_the_normal_stays_unit() {
        let t = v(1.0, 0.0, 0.0);
        let normal = v(0.0, 1.0, 0.0);
        // A positive amount turns off the wall's side, a negative one towards it: the
        // correction's own sign.
        let off = slid_off(t, normal, 0.5).unwrap();
        assert!((off.len() - 1.0).abs() < 1e-12);
        assert!((off.y + 0.5 / (1.25_f64).sqrt()).abs() < 1e-12, "{off:?}");
        let on = slid_off(t, normal, -0.5).unwrap();
        assert!((on.y - 0.5 / (1.25_f64).sqrt()).abs() < 1e-12, "{on:?}");
        // Square to the wall it cannot turn at all.
        assert_eq!(turn_share(t, t), 0.0);
        assert!((turn_share(t, normal) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn a_cylinders_clearance_reads_outside_it() {
        // The cylinder of radius 3 about the z axis through the origin.
        let wall = LeanWall::Cylinder {
            origin: v(0.0, 0.0, 0.0),
            axis: v(0.0, 0.0, 1.0),
            radius: 3.0,
        };
        // Outside, on, and inside by a millimetre — the height over the axis counts, not z.
        assert_eq!(wall.clearance(v(5.0, 0.0, 100.0)), 2.0);
        assert_eq!(wall.clearance(v(0.0, -3.0, -7.0)), 0.0);
        assert_eq!(wall.clearance(v(2.0, 0.0, 0.0)), -1.0);
        // The outward normal at a point is the radial one, from the axis to it.
        assert_eq!(wall.outward(v(5.0, 0.0, 4.0)), Some(v(1.0, 0.0, 0.0)));
        assert_eq!(wall.outward(v(0.0, -2.0, 9.0)), Some(v(0.0, -1.0, 0.0)));
        // On the axis it has no side to name.
        assert_eq!(wall.outward(v(0.0, 0.0, 5.0)), None);
    }

    #[test]
    fn segment_clearance_includes_the_ends_and_the_interior() {
        let a = v(80.0, 0.0, -2.0);
        let b = v(81.0, 0.0, 8.0);
        let wall = LeanWall::Cylinder {
            origin: v(80.5, 2.48, 0.0),
            axis: Vec3::Z,
            radius: 2.5,
        };
        // The ends are sqrt(2.48² + 0.5²) from the axis, the midpoint just 2.48.
        assert!(wall.clearance(a) > 0.0 && wall.clearance(b) > 0.0);
        assert!((wall.segment_clearance(a, b) + 0.02).abs() < 1e-12);
        assert!((wall.segment_clearance(b, a) + 0.02).abs() < 1e-12);
        // A point, an axial segment, and a segment directed away from the axis.
        for end in [a, a + Vec3::Z, a - Vec3::X] {
            assert_eq!(wall.segment_clearance(a, end), wall.clearance(a));
        }
        let plane = LeanWall::Plane {
            point: Vec3::ZERO,
            normal: Vec3::Z,
        };
        assert_eq!(plane.segment_clearance(b, a), -2.0);
    }

    #[test]
    fn cylinder_length_follows_the_winding_not_just_the_ends() {
        use std::f64::consts::PI;

        let wall = LeanWall::Cylinder {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            radius: 1.0,
        };
        let a = v(1.0, 1.0, 0.0);
        let b = v(1.0, -1.0, 3.0);
        let c = v(-1.0, 1.0, 0.0);
        let d = v(-1.0, -1.0, 0.0);
        // The chord touches x = 1. The other way takes two unit tangents
        // and half the unit circle, plus a full turn for each extra loop.
        assert_eq!(wall.wrap_length(&[a, b]), Some(a.dist(b)));
        let mut around = [a, c, d, b];
        assert!((wall.wrap_angle(&around).unwrap() - 1.5 * PI).abs() < 1e-12);
        around.reverse();
        assert!((wall.wrap_angle(&around).unwrap() + 1.5 * PI).abs() < 1e-12);
        assert!((wall.wrap_length(&around).unwrap() - (2.0 + PI).det_hypot(3.0)).abs() < 1e-12);
        let twice = [a, c, d, b, a, c, d, b];
        assert!(
            (wall.wrap_length(&twice).unwrap() - (2.0 + 3.0 * PI).det_hypot(3.0)).abs() < 1e-12
        );
        assert_eq!(wall.wrap_angle(&[a, d]), None);
        assert_eq!(wall.wrap_angle(&[a, Vec3::ZERO, b]), None);
        assert_eq!(wall.wrap_length(&[a, a * 0.5]), None);
    }

    #[test]
    fn tangent_shares_split_the_normal_on_the_basis() {
        let u = v(1.0, 0.0, 0.0);
        let w = v(0.0, 1.0, 0.0);
        let normal = v(0.6, 0.8, 0.0);
        assert_eq!(tangent_shares(u, w, normal), [0.6, 0.8]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
