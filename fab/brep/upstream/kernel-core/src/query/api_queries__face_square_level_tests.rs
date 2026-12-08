
    use super::*;

    /// A plane z = 3 seen from an origin at z = 0.5 along +Z (any length of direction): level
    /// 2.5; the same plane along -Z: -2.5; a direction tilted past the model tolerance, or a
    /// side normal: none; a direction of no length: refused.
    #[test]
    fn a_plane_square_to_the_direction_is_found_at_its_signed_level() {
        let n = Vec3::new(0.0, 0.0, 1.0);
        let c = Vec3::new(4.0, 7.0, 3.0);
        let o = Vec3::new(5.0, 5.0, 0.5);
        let level = |dir: Vec3, n: Vec3| face_square_level(n, 1e-16, c, dir, o).unwrap();
        assert_eq!(level(Vec3::new(0.0, 0.0, 2.0), n), Some(2.5));
        assert_eq!(level(Vec3::new(0.0, 0.0, -1.0), n), Some(-2.5));
        assert_eq!(level(Vec3::new(0.0, 0.01, 1.0), n), None);
        assert_eq!(
            level(Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 0.0)),
            None
        );
        assert!(face_square_level(n, 1e-16, c, Vec3::new(0.0, 0.0, 0.0), o).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
