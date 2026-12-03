
    use super::{bounds_size, normal_dot};
    use crate::Vec3;

    #[test]
    fn normal_dot_measures_alignment() {
        assert_eq!(
            normal_dot(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
            0.0
        );
        assert_eq!(
            normal_dot(Vec3::new(1.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0)),
            -1.0
        );
    }

    #[test]
    fn bounds_size_rejects_invalid_extents() {
        assert_eq!(
            bounds_size([1.0, 2.0, 3.0], [4.0, 7.0, 9.0]),
            Some([3.0, 5.0, 6.0])
        );
        assert_eq!(bounds_size([1.0, 2.0, 3.0], [0.0, 7.0, 9.0]), None);
        assert_eq!(bounds_size([1.0, 2.0, 3.0], [1.0, 7.0, 9.0]), None);
        assert_eq!(
            bounds_size([0.0, 0.0, 0.0], [f64::INFINITY, 1.0, 1.0]),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
