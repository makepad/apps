
    use super::inner_rail;

    #[test]
    fn rounded_thread_uses_the_cylinder_on_the_occupied_side() {
        let tolerance = 1e-8;
        assert_eq!(inner_rail(7.0, 5.0, 2.0, tolerance), Some(false));
        assert_eq!(inner_rail(3.0, 5.0, 2.0, tolerance), Some(true));
        assert_eq!(inner_rail(5.0, 5.0, 2.0, tolerance), None);
        assert_eq!(inner_rail(7.0 + 2.0 * tolerance, 5.0, 2.0, tolerance), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
