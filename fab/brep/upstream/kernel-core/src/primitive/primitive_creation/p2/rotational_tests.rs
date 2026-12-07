
    use super::*;

    #[test]
    fn a_full_turn_is_within_360_times_the_effective_zero() {
        assert!(full_rotation(360.0));
        assert!(full_rotation(360.0 + 3.5e-10));
        assert!(full_rotation(360.0 - 3.5e-10));
        assert!(!full_rotation(360.0 + 3.7e-10));
        assert!(!full_rotation(359.9));
        assert!(!full_rotation(-360.0));
    }

    #[test]
    fn one_revolution_is_capped_unless_it_is_a_full_turn() {
        let partial = sweep_options(false);
        assert_eq!(
            (
                partial.repetitions,
                partial.cap_ends,
                partial.test_continuity
            ),
            (1, true, true)
        );
        assert!(!sweep_options(true).cap_ends);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
