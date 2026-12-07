
    use super::*;

    #[test]
    fn joint_offset_axes_on_a_top_face_are_world_x_and_y() {
        assert_eq!(
            joint_offset_axes([0.0, 0.0, 1.0]).unwrap(),
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        );
    }

    #[test]
    fn joint_offset_axes_on_a_tilted_face_lie_in_its_plane() {
        let n = [0.0, 0.6, 0.8];
        for w in joint_offset_axes(n).unwrap() {
            let along = w[0] * n[0] + w[1] * n[1] + w[2] * n[2];
            assert!(along.abs() < 1e-12, "{w:?}");
        }
        assert_eq!(joint_offset_axes([0.0; 3]), Err(Error::Argument));
    }

    #[test]
    fn joint_offset_map_turns_world_x_into_the_frame() {
        let up = [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let m = joint_offset_map(&up, 1.0).unwrap();
        // Offset X = 10 is the joint's y = 10 (and x = 0).
        assert_eq!([m[0][0] * 10.0, m[1][0] * 10.0], [-0.0, 10.0]);
        assert_eq!(
            joint_offset_map(&[[f64::INFINITY; 4]; 4], 1.0),
            Err(Error::Argument)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
