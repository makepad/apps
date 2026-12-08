
    use super::*;

    #[test]
    fn an_outside_wall_and_a_bore_wrap_the_same_way_about_their_own_normals() {
        let z = [0.0, 0.0, 1.0];
        let outside = wall_frame([0.0, 1.0, 0.0], [0.0, 10.0, 0.0], z, 10.0, true, 1e-8).unwrap();
        assert_eq!(outside.radial, [0.0, 1.0, 0.0]);
        assert_eq!(outside.tangent, [-1.0, 0.0, 0.0]);
        // A bore takes the normal either way; the contact line is the same.
        for n in [1.0, -1.0] {
            let bore = wall_frame([0.0, n, 0.0], [0.0, 8.0, 0.0], z, 8.0, false, 1e-8).unwrap();
            assert_eq!(bore.radial, [0.0, 1.0, 0.0]);
            assert_eq!(bore.tangent, [1.0, 0.0, 0.0]);
        }
    }

    #[test]
    fn a_plane_that_does_not_touch_or_leans_has_no_frame() {
        let z = [0.0, 0.0, 1.0];
        // The wrong side of an outside wall, a plane clear of the wall, a plane across the axis.
        assert!(wall_frame([0.0, 1.0, 0.0], [0.0, -10.0, 0.0], z, 10.0, true, 1e-8).is_none());
        assert!(wall_frame([0.0, 1.0, 0.0], [0.0, 9.0, 0.0], z, 10.0, true, 1e-8).is_none());
        assert!(wall_frame([0.0, 0.0, 1.0], [0.0, 0.0, 10.0], z, 10.0, false, 1e-8).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
