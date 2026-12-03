
    use super::*;
    use crate::math::det;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn a_plates_end_face_lies_in_its_wall_and_a_boss_does_not() {
        // A plate 2 thick: top face z = 2 facing up, so the wall is 0 <= z <= 2.
        let plate = Wall::Flat {
            face: OutwardPlane {
                point: v(7.0, -3.0, 2.0),
                outward: v(0.0, 0.0, 5.0),
            },
            thickness: 2.0,
        };
        // The end face x = 40: its corners at z = 0 and z = 2.
        let end = [
            v(40.0, 0.0, 0.0),
            v(40.0, 30.0, 0.0),
            v(40.0, 30.0, 2.0),
            v(40.0, 0.0, 2.0),
        ];
        assert!(wall_holds(&plate, &end, 0.0).unwrap());
        // A boss standing 14 above the top: its top corners are 14 out of the wall.
        let boss = [v(40.0, 25.0, 2.0), v(40.0, 25.0, 16.0)];
        assert!(!wall_holds(&plate, &boss, 1e-6).unwrap());
        // Just past the face by less than the slack is in; by more is out.
        assert!(wall_holds(&plate, &[v(0.0, 0.0, 2.0 + 1e-7)], 1e-6).unwrap());
        assert!(!wall_holds(&plate, &[v(0.0, 0.0, -2e-6)], 1e-6).unwrap());
        assert!(wall_holds(&plate, &[], 0.0).unwrap());
    }

    #[test]
    fn a_tubes_end_ring_lies_in_its_wall_and_its_axis_does_not() {
        // Radii 8 and 10 about the z axis through (1, 2, 0).
        let tube = Wall::Round {
            axis_point: v(1.0, 2.0, 0.0),
            axis: v(0.0, 0.0, -3.0),
            inner: 8.0,
            outer: 10.0,
        };
        // The end ring at z = 50: radius 8 and 10 on the x side, 9 at 45 degrees (9/sqrt 2 each way).
        let s = 9.0 * 0.5_f64.sqrt();
        let ring = [
            v(9.0, 2.0, 50.0),
            v(11.0, 2.0, 50.0),
            v(1.0 + s, 2.0 + s, 50.0),
        ];
        assert!(wall_holds(&tube, &ring, 0.0).unwrap());
        assert!(!wall_holds(&tube, &[v(1.0, 2.0, 50.0)], 1e-6).unwrap());
        assert!(!wall_holds(&tube, &[v(12.0, 2.0, 0.0)], 1e-6).unwrap());
    }

    #[test]
    fn nonsense_walls_and_points_are_refused() {
        let good = Wall::Flat {
            face: OutwardPlane {
                point: v(0.0, 0.0, 0.0),
                outward: v(0.0, 0.0, 1.0),
            },
            thickness: 1.0,
        };
        let p = [v(0.0, 0.0, 0.5)];
        assert!(wall_holds(&good, &p, f64::NAN).is_err());
        assert!(wall_holds(&good, &p, -1.0).is_err());
        assert!(wall_holds(&good, &[v(f64::INFINITY, 0.0, 0.0)], 0.0).is_err());
        for wall in [
            Wall::Flat {
                face: OutwardPlane {
                    point: v(0.0, 0.0, 0.0),
                    outward: v(0.0, 0.0, 0.0),
                },
                thickness: 1.0,
            },
            Wall::Flat {
                face: OutwardPlane {
                    point: v(0.0, 0.0, 0.0),
                    outward: v(0.0, 0.0, 1.0),
                },
                thickness: -1.0,
            },
            Wall::Round {
                axis_point: v(0.0, 0.0, 0.0),
                axis: v(0.0, 0.0, 1.0),
                inner: 5.0,
                outer: 5.0,
            },
            Wall::Round {
                axis_point: v(0.0, 0.0, 0.0),
                axis: v(0.0, 0.0, 1.0),
                inner: 0.0,
                outer: 5.0,
            },
            Wall::Round {
                axis_point: v(0.0, f64::NAN, 0.0),
                axis: v(0.0, 0.0, 1.0),
                inner: 1.0,
                outer: 5.0,
            },
        ] {
            assert!(wall_holds(&wall, &p, 0.0).is_err(), "{wall:?}");
        }
    }

    #[test]
    fn a_polygons_area_is_its_closed_form_in_any_plane() {
        // A 38 x 20 rectangle in the plane y = 1: 760.
        let rect = [
            v(2.0, 1.0, 0.0),
            v(40.0, 1.0, 0.0),
            v(40.0, 1.0, 20.0),
            v(2.0, 1.0, 20.0),
        ];
        assert!((polygon_area(&rect).unwrap() - 760.0).abs() < 1e-9);
        // An L of legs 40 and 30, 2 wide, in z = 5: 40 * 2 + 28 * 2 = 136, either winding.
        let l = [
            v(0.0, 0.0, 5.0),
            v(40.0, 0.0, 5.0),
            v(40.0, 2.0, 5.0),
            v(2.0, 2.0, 5.0),
            v(2.0, 30.0, 5.0),
            v(0.0, 30.0, 5.0),
        ];
        assert!((polygon_area(&l).unwrap() - 136.0).abs() < 1e-9);
        let back: Vec<Vec3> = l.iter().rev().copied().collect();
        assert!((polygon_area(&back).unwrap() - 136.0).abs() < 1e-9);
        // A triangle tilted 45 degrees: legs 2 along x and 2 sqrt 2 up the slope: area 2 sqrt 2.
        let tri = [v(0.0, 0.0, 0.0), v(2.0, 0.0, 0.0), v(0.0, 2.0, 2.0)];
        assert!((polygon_area(&tri).unwrap() - 2.0 * 2.0_f64.sqrt()).abs() < 1e-12);
        assert_eq!(polygon_area(&rect[..2]).unwrap(), 0.0);
        assert_eq!(polygon_area(&[]).unwrap(), 0.0);
        // A unit square 2^27 from the origin has area 1, as it has at the origin.
        let far = det::powi(2.0_f64, 27);
        let square = |l: f64| {
            [
                v(l, l, 0.0),
                v(l + 1.0, l, 0.0),
                v(l + 1.0, l + 1.0, 0.0),
                v(l, l + 1.0, 0.0),
            ]
        };
        assert_eq!(polygon_area(&square(0.0)).unwrap(), 1.0);
        assert_eq!(polygon_area(&square(far)).unwrap(), 1.0);
        assert!(polygon_area(&[v(f64::NAN, 0.0, 0.0), rect[1], rect[2]]).is_err());
    }

    #[test]
    fn a_point_drops_onto_a_plane_and_reads_back_in_its_frame() {
        // The plane x + y = 2 (normal (1, 1, 0)/sqrt 2): (3, 3, 7) is 4/sqrt 2 in front of it and
        // drops to (1, 1, 7).
        let plane = OutwardPlane {
            point: v(2.0, 0.0, 0.0),
            outward: v(4.0, 4.0, 0.0),
        };
        let p = onto_plane(&plane, v(3.0, 3.0, 7.0)).unwrap();
        assert!((p - v(1.0, 1.0, 7.0)).length() < 1e-12, "{p:?}");
        assert!(onto_plane(&plane, v(f64::NAN, 0.0, 0.0)).is_err());
        // A frame at (1, 1, 1) with axes x and z: (4, 9, -2) reads (3, -3), and back to (4, 1, -2).
        let frame = Frame {
            origin: v(1.0, 1.0, 1.0),
            x: v(1.0, 0.0, 0.0),
            y: v(0.0, 0.0, 1.0),
        };
        let uv = in_frame(&frame, v(4.0, 9.0, -2.0)).unwrap();
        assert!(
            (uv[0] - 3.0).abs() < 1e-12 && (uv[1] + 3.0).abs() < 1e-12,
            "{uv:?}"
        );
        let back = from_frame(&frame, uv).unwrap();
        assert!((back - v(4.0, 1.0, -2.0)).length() < 1e-12, "{back:?}");
        assert!(from_frame(&frame, [f64::INFINITY, 0.0]).is_err());
        let broken = Frame {
            origin: v(f64::NAN, 0.0, 0.0),
            ..frame
        };
        assert!(in_frame(&broken, v(0.0, 0.0, 0.0)).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
