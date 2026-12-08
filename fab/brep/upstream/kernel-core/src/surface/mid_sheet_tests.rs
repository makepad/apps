
    use super::*;
    use crate::math::det;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn a_wall_read_through_huge_normals_holds_what_it_did() {
        // A plate 2 thick, z = 0 to 2, and the 3 degree wedge behind z = 2 and z = 0, their
        // normals scaled so far up that their squared length overflows: a point outside each is
        // still outside, one inside still inside.
        let t = 3.0_f64.to_radians();
        let plate = |s: f64| Wall::Flat {
            face: OutwardPlane {
                point: v(0.0, 0.0, 2.0),
                outward: v(0.0, 0.0, s),
            },
            thickness: 2.0,
        };
        let wedge = |s: f64| Wall::Drafted {
            first: OutwardPlane {
                point: v(0.0, 0.0, 2.0),
                outward: v(-det::sin(t) * s, 0.0, det::cos(t) * s),
            },
            second: OutwardPlane {
                point: v(0.0, 0.0, 0.0),
                outward: v(0.0, 0.0, -s),
            },
        };
        for s in [1.0, 1e200] {
            assert!(
                wall_holds(&plate(s), &[v(5.0, 0.0, 1.0)], 0.0).unwrap(),
                "{s:e}"
            );
            assert!(
                !wall_holds(&plate(s), &[v(5.0, 0.0, 3.0)], 0.0).unwrap(),
                "{s:e}"
            );
            assert!(
                wall_holds(&wedge(s), &[v(5.0, 0.0, 1.0)], 0.0).unwrap(),
                "{s:e}"
            );
            assert!(
                !wall_holds(&wedge(s), &[v(5.0, 0.0, 5.0)], 0.0).unwrap(),
                "{s:e}"
            );
        }
        assert!(wall_holds(&plate(0.0), &[v(5.0, 0.0, 1.0)], 0.0).is_err());
    }

    #[test]
    fn eroding_copies_are_the_region_moved_eight_ways_and_refuse_a_bad_width() {
        use crate::prism::profile::{Loop2, Seg2};
        let c = [
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ];
        let segs = (0..4)
            .map(|k| Seg2::Line {
                a: c[k],
                b: c[(k + 1) % 4],
            })
            .collect();
        let square = Region2 {
            outer: Loop2 { segs },
            holes: Vec::new(),
        };
        let copies = eroding_copies(std::slice::from_ref(&square), 0.2).unwrap();
        assert_eq!(copies.len(), 9);
        // The square itself, then each corner moved 0.1 one way, the first along x.
        assert_eq!(copies[0], vec![square.clone()]);
        let step = 0.1;
        let first = copies[1][0].outer.segs[0].start();
        assert!(
            (first.x - step).abs() < 1e-12 && first.y.abs() < 1e-12,
            "{first:?}"
        );
        for c in copies.iter().skip(1) {
            let p = c[0].outer.segs[0].start();
            assert!(
                ((p.x * p.x + p.y * p.y).sqrt() - step).abs() < 1e-12,
                "{p:?}"
            );
        }
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(
                eroding_copies(std::slice::from_ref(&square), bad).is_err(),
                "{bad}"
            );
        }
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

    #[test]
    fn a_drafted_wall_holds_the_wedge_behind_both_faces() {
        // The bottom z = 0 facing down, the top through (0, 0, 2) tilted 5 degrees about y.
        let t = 5.0_f64.to_radians();
        let wall = Wall::Drafted {
            first: OutwardPlane {
                point: v(0.0, 0.0, 2.0),
                outward: v(-det::sin(t), 0.0, det::cos(t)),
            },
            second: OutwardPlane {
                point: v(0.0, 0.0, 0.0),
                outward: v(0.0, 0.0, -1.0),
            },
        };
        // Inside, on either face, and 10 along x where the top has risen 10 tan 5 degrees.
        let rise = 2.0 + 10.0 * det::tan(t);
        let inside = [
            v(0.0, 0.0, 1.0),
            v(0.0, 5.0, 0.0),
            v(10.0, 0.0, rise - 1e-9),
        ];
        assert!(wall_holds(&wall, &inside, 0.0).unwrap());
        // Above the top, below the bottom, and past the line the faces meet in.
        for p in [v(0.0, 0.0, 2.1), v(0.0, 0.0, -0.1), v(-30.0, 0.0, 0.0)] {
            assert!(!wall_holds(&wall, &[p], 0.0).unwrap(), "{p:?}");
        }
        // The slack reaches a little out of the wall.
        assert!(wall_holds(&wall, &[v(0.0, 0.0, -0.05)], 0.1).unwrap());
        let bad = Wall::Drafted {
            first: OutwardPlane {
                point: v(0.0, 0.0, 0.0),
                outward: v(0.0, 0.0, 0.0),
            },
            second: OutwardPlane {
                point: v(0.0, 0.0, 0.0),
                outward: v(0.0, 0.0, -1.0),
            },
        };
        assert!(wall_holds(&bad, &[v(0.0, 0.0, 0.0)], 0.0).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
