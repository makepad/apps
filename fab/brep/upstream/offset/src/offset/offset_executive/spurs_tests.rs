
    use super::*;

    #[test]
    fn segments_that_cross_in_their_interiors_touch() {
        let a = (Point3::new(0.0, 0.0, 0.0), Point3::new(4.0, 4.0, 0.0));
        let c = (Point3::new(0.0, 4.0, 0.0), Point3::new(6.0, 0.0, 0.0));
        assert!(segments_touch(a.0, a.1, c.0, c.1, 1e-7));
    }

    #[test]
    fn separate_and_parallel_segments_do_not_touch() {
        let p = Point3::new(0.0, 0.0, 0.0);
        let q = Point3::new(4.0, 0.0, 0.0);
        let above = Point3::new(0.0, 1.0, 0.0);
        let above_end = Point3::new(4.0, 1.0, 0.0);
        assert!(!segments_touch(p, q, above, above_end, 1e-7));
        let far = Point3::new(9.0, 0.0, 0.0);
        let far_end = Point3::new(12.0, 0.0, 0.0);
        assert!(!segments_touch(p, q, far, far_end, 1e-7));
        assert!(segments_touch(
            p,
            q,
            Point3::new(3.0, 0.0, 0.0),
            far_end,
            1e-7
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
