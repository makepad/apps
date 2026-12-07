
    use super::*;

    

    #[test]
    fn a_point_shows_as_parameters_write_it() {
        assert_eq!(
            Vec3::new(-1060.6601717798214, 1060.66, 0.0).to_string(),
            "[-1060.66, 1060.66, 0]"
        );
        assert_eq!(Vec3::new(-0.0001, 2.5, -0.0).to_string(), "[0, 2.5, 0]");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
