
    use super::*;

    #[test]
    fn a_plates_end_face_is_in_its_wall_through_ops() {
        // Top face z = 2 facing up, 2 thick: the end face's corners at z 0 and 2 are in.
        let wall = Wall::Flat {
            face: OutwardPlane {
                point: [0.0, 0.0, 2.0],
                outward: [0.0, 0.0, 1.0],
            },
            thickness: 2.0,
        };
        assert!(wall_holds(&wall, &[[40.0, 0.0, 0.0], [40.0, 30.0, 2.0]], 0.0).unwrap());
        assert!(!wall_holds(&wall, &[[40.0, 0.0, 3.0]], 1e-6).unwrap());
        assert!(wall_holds(&wall, &[[0.0, 0.0, 1.0]], f64::NAN).is_err());
        // A bore's rim between radii 8 and 10 about z.
        let tube = Wall::Round {
            axis_point: [0.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            inner: 8.0,
            outer: 10.0,
        };
        assert!(wall_holds(&tube, &[[9.0, 0.0, 4.0], [0.0, -10.0, 0.0]], 0.0).unwrap());
    }

    #[test]
    fn area_projection_and_frames_through_ops() {
        // A 38 x 20 rectangle in y = 1: 760.
        let rect = [
            [2.0, 1.0, 0.0],
            [40.0, 1.0, 0.0],
            [40.0, 1.0, 20.0],
            [2.0, 1.0, 20.0],
        ];
        assert!((polygon_area(&rect).unwrap() - 760.0).abs() < 1e-9);
        // (5, 7, 9) dropped onto z = 1 is (5, 7, 1).
        let floor = OutwardPlane {
            point: [0.0, 0.0, 1.0],
            outward: [0.0, 0.0, -2.0],
        };
        assert_eq!(
            onto_plane(&floor, [5.0, 7.0, 9.0]).unwrap(),
            [5.0, 7.0, 1.0]
        );
        // A frame at (0, 0, 1) with axes y and -x: (5, 7, 1) reads (7, -5) and back.
        let f = Frame {
            origin: [0.0, 0.0, 1.0],
            x: [0.0, 1.0, 0.0],
            y: [-1.0, 0.0, 0.0],
        };
        assert_eq!(in_frame(&f, [5.0, 7.0, 1.0]).unwrap(), [7.0, -5.0]);
        assert_eq!(from_frame(&f, [7.0, -5.0]).unwrap(), [5.0, 7.0, 1.0]);
        assert!(polygon_area(&[[f64::NAN, 0.0, 0.0]]).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
