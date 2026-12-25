
    use super::*;

    /// A cut is the same as itself read back with a rounding, and not the same moved by a
    /// micrometre, turned over, or through another point of the same plane.
    #[test]
    fn a_cut_is_the_same_to_a_rounding_only() {
        let cut = (Vec3::new(20.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
        assert!(same_cut(cut, (Vec3::new(20.0 + 1e-12, 0.0, 0.0), cut.1)));
        assert!(!same_cut(cut, (Vec3::new(20.001, 0.0, 0.0), cut.1)));
        assert!(!same_cut(cut, (cut.0, Vec3::new(-1.0, 0.0, 0.0))));
        assert!(!same_cut(cut, (Vec3::new(20.0, 5.0, 0.0), cut.1)));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
